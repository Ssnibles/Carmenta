//! Application state, messages and effects.
//!
//! The model is independent of GPUI. [`Model::update`] is a pure transition
//! that returns effects; `AppView` in `runtime.rs` runs them against the editor
//! and preview entities.

use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use crate::math::{self, MathCache, MathResult, Request};

/// How long after an edit scroll sync ignores the editor's caret movement.
/// The caret reveal already positions the preview during this window.
const EDIT_GRACE: Duration = Duration::from_millis(200);

/// Which pane produced a scroll message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Editor,
    Preview,
}

/// Events the view sends to the model.
pub enum Msg {
    /// The editor text changed, with the caret position after the edit.
    Edited {
        source: String,
        cursor: usize,
        at: Instant,
    },
    /// The caret moved without an edit. `selecting` suppresses reveals while
    /// a range is being dragged.
    CursorMoved { cursor: usize, selecting: bool },
    /// A pane scrolled. The snapshot lets the model decide without reading
    /// GPUI entities itself.
    Scrolled {
        source: Pane,
        editor_offset: f32,
        editor_max: f32,
        preview_offset: f32,
        preview_max: f32,
    },
    /// A background Typst compile finished. Stale generations are dropped.
    MathsCompiled {
        generation: u64,
        results: Vec<(String, MathResult)>,
    },
    /// Expand or collapse the error card.
    ToggleErrors,
    /// Turn the Vim-like modal layer on or off.
    ToggleVim,
}

/// Effects the view performs after an update.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Replace the Markdown the preview renders.
    SetPreviewText(String),
    /// Scroll the preview to a source byte offset. The view converts it to a
    /// rendered range before calling `reveal_range`.
    Reveal(usize),
    /// Re-measure inline maths after new SVGs landed.
    InvalidatePreview,
    /// Repaint the root view, for example after the error list changed.
    Notify,
    /// Compile these expressions in the background.
    Compile {
        generation: u64,
        requests: Vec<Request>,
    },
    /// Proportional scroll targets, in logical pixels from the top.
    SetPreviewOffset(f32),
    SetEditorOffset(f32),
}

/// The application model.
pub struct Model {
    source: String,
    cursor: usize,
    cache: MathCache,
    errors: Vec<String>,
    error_expanded: bool,
    vim_enabled: bool,
    /// Maths requests from the last source, kept to rebuild errors.
    maths: Vec<Request>,
    /// Incremented on every source change; compile results carry it so older
    /// results can be ignored.
    generation: u64,
    last_edit: Option<Instant>,
    last_editor_scroll: f32,
    last_preview_scroll: f32,
    last_preview_extent: f32,
    /// An editor offset requested by a preview scroll. The editor applies it
    /// after a layout, so the next notification is not a user scroll.
    pending_editor_scroll: Option<f32>,
}

impl Default for Model {
    fn default() -> Self {
        Self {
            source: String::new(),
            cursor: 0,
            cache: MathCache::default(),
            errors: Vec::new(),
            error_expanded: false,
            vim_enabled: false,
            maths: Vec::new(),
            generation: 0,
            last_edit: None,
            last_editor_scroll: 0.,
            last_preview_scroll: 0.,
            last_preview_extent: 0.,
            pending_editor_scroll: None,
        }
    }
}

impl Model {
    /// The shared cache the maths plugins read from.
    pub fn cache(&self) -> &MathCache {
        &self.cache
    }

    /// The caret position in the source, used by the view to decide whether a
    /// notification is a caret move or a scroll.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn errors(&self) -> &[String] {
        &self.errors
    }

    pub fn error_expanded(&self) -> bool {
        self.error_expanded
    }

    pub fn vim_enabled(&self) -> bool {
        self.vim_enabled
    }

    /// The only state transition. It is pure: no GPUI, no IO, no widgets.
    pub fn update(&mut self, msg: Msg) -> Vec<Effect> {
        match msg {
            Msg::Edited { source, cursor, at } => self.edited(source, cursor, at),
            Msg::CursorMoved { cursor, selecting } => self.cursor_moved(cursor, selecting),
            Msg::Scrolled {
                source,
                editor_offset,
                editor_max,
                preview_offset,
                preview_max,
            } => self.scrolled(
                source,
                editor_offset,
                editor_max,
                preview_offset,
                preview_max,
            ),
            Msg::MathsCompiled {
                generation,
                results,
            } => self.maths_compiled(generation, results),
            Msg::ToggleErrors => {
                self.error_expanded = !self.error_expanded;
                vec![Effect::Notify]
            }
            Msg::ToggleVim => {
                self.vim_enabled = !self.vim_enabled;
                vec![Effect::Notify]
            }
        }
    }

    /// A source edit. Only changed formulas survive in the cache, and only
    /// missing ones are compiled; prose edits therefore do no Typst work.
    fn edited(&mut self, source: String, cursor: usize, at: Instant) -> Vec<Effect> {
        self.last_edit = Some(at);
        let moved = cursor != self.cursor;
        self.cursor = cursor;

        if source == self.source {
            return if moved {
                vec![Effect::Reveal(cursor)]
            } else {
                Vec::new()
            };
        }

        self.source = source;
        self.generation = self.generation.wrapping_add(1);
        self.maths = math::expressions(&self.source);

        let live: HashSet<String> = self
            .maths
            .iter()
            .map(|request| request.key.clone())
            .collect();
        self.cache.retain(&live);
        self.errors = errors_for(&self.cache, &self.maths);

        let pending: Vec<Request> = self
            .maths
            .iter()
            .filter(|request| !self.cache.contains(&request.key))
            .cloned()
            .collect();

        // The text reaches the preview before the compile result, so the view
        // shows the source while Typst works and the image when it lands.
        let mut effects = vec![
            Effect::SetPreviewText(self.source.clone()),
            Effect::Reveal(cursor),
            Effect::Notify,
        ];

        if !pending.is_empty() {
            effects.push(Effect::Compile {
                generation: self.generation,
                requests: pending,
            });
        }

        effects
    }

    /// A caret move. Range selections are ignored until they collapse, so
    /// dragging a selection does not make the preview chase the pointer.
    fn cursor_moved(&mut self, cursor: usize, selecting: bool) -> Vec<Effect> {
        if cursor == self.cursor {
            return Vec::new();
        }

        self.cursor = cursor;

        if selecting {
            Vec::new()
        } else {
            vec![Effect::Reveal(cursor)]
        }
    }

    /// Merge compiled SVGs into the cache. A result from an older source is
    /// ignored; the newer edit will have its own generation.
    fn maths_compiled(
        &mut self,
        generation: u64,
        results: Vec<(String, MathResult)>,
    ) -> Vec<Effect> {
        if generation != self.generation {
            return Vec::new();
        }

        for (key, result) in results {
            self.cache.insert(key, result);
        }
        self.errors = errors_for(&self.cache, &self.maths);

        vec![Effect::InvalidatePreview, Effect::Notify]
    }

    /// Proportional scroll sync. The editor and preview have different content
    /// heights and offsets, so progress is compared as a fraction, not pixels.
    fn scrolled(
        &mut self,
        source: Pane,
        editor_offset: f32,
        editor_max: f32,
        preview_offset: f32,
        preview_max: f32,
    ) -> Vec<Effect> {
        // A preview scroll sets the editor's offset, which lands after a
        // layout. The first editor notification arrives before that, so ignore
        // it until the requested offset is actually in effect.
        if source == Pane::Editor
            && let Some(pending) = self.pending_editor_scroll
        {
            let changed = (editor_offset - self.last_editor_scroll).abs() > 1.;
            self.last_preview_scroll = preview_offset;
            self.last_preview_extent = preview_max;

            if !changed && (editor_offset - pending).abs() > 2. {
                self.last_editor_scroll = editor_offset;
                return Vec::new();
            }

            self.pending_editor_scroll = None;
            self.last_editor_scroll = editor_offset;

            if editor_max <= 1. || preview_max <= 1. {
                return Vec::new();
            }

            let target = preview_max * (editor_offset / editor_max).clamp(0., 1.);
            self.last_preview_scroll = target;
            return vec![Effect::SetPreviewOffset(target)];
        }

        // Typing can move the editor to reveal the caret. The caret reveal
        // handles the preview; proportional sync must not drag it along.
        if source == Pane::Editor && self.last_edit.is_some_and(|at| at.elapsed() < EDIT_GRACE) {
            self.last_editor_scroll = editor_offset;
            self.last_preview_scroll = preview_offset;
            self.last_preview_extent = preview_max;
            return Vec::new();
        }

        let editor_changed = (editor_offset - self.last_editor_scroll).abs() > 1.;
        let preview_changed = (preview_offset - self.last_preview_scroll).abs() > 1.;
        // A reflow moves the preview without the user scrolling. Only a change
        // in extent can tell the two apart.
        let preview_reflowed =
            self.last_preview_extent > 0.5 && (preview_max - self.last_preview_extent).abs() > 1.;

        self.last_editor_scroll = editor_offset;
        self.last_preview_scroll = preview_offset;
        self.last_preview_extent = preview_max;

        if editor_max <= 1. || preview_max <= 1. {
            return Vec::new();
        }

        match source {
            Pane::Editor if editor_changed => {
                let target = preview_max * (editor_offset / editor_max).clamp(0., 1.);
                self.last_preview_scroll = target;
                vec![Effect::SetPreviewOffset(target)]
            }
            Pane::Preview if preview_changed && !preview_reflowed => {
                let target = editor_max * (preview_offset / preview_max).clamp(0., 1.);
                self.pending_editor_scroll = Some(target);
                vec![Effect::SetEditorOffset(target)]
            }
            _ => Vec::new(),
        }
    }
}

fn errors_for(cache: &MathCache, requests: &[Request]) -> Vec<String> {
    // Errors are stored alongside successful images so a changed formula does
    // not have to be recompiled just to show that it is still broken.
    requests
        .iter()
        .filter_map(|request| match cache.get(&request.key) {
            Some(Err(error)) => Some(format!("{}\n\n{error}", describe(request))),
            _ => None,
        })
        .collect()
}

fn describe(request: &Request) -> String {
    if request.display {
        format!("$$ {} $$", request.source)
    } else {
        format!("${}$", request.source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(model: &mut Model, source: &str) -> Vec<Effect> {
        model.update(Msg::Edited {
            source: source.to_owned(),
            cursor: 0,
            at: Instant::now(),
        })
    }

    #[::core::prelude::v1::test]
    fn edit_updates_preview_and_compiles_missing_maths() {
        let mut model = Model::default();
        let effects = edit(&mut model, "Text $x^2$");

        assert!(matches!(effects[0], Effect::SetPreviewText(_)));
        assert!(effects.contains(&Effect::Reveal(0)));
        assert!(
            effects
                .iter()
                .any(|effect| matches!(effect, Effect::Compile { .. }))
        );
    }

    #[::core::prelude::v1::test]
    fn stale_compile_results_do_not_reach_the_cache() {
        let mut model = Model::default();
        edit(&mut model, "Text $x$");

        let effects = model.update(Msg::MathsCompiled {
            generation: model.generation + 1,
            results: vec![("i:x".to_owned(), Err("stale".to_owned()))],
        });

        assert!(effects.is_empty());
        assert!(model.errors.is_empty());
    }

    #[::core::prelude::v1::test]
    fn compile_errors_become_the_error_list() {
        let mut model = Model::default();
        edit(&mut model, "Text $x$");

        let effects = model.update(Msg::MathsCompiled {
            generation: model.generation,
            results: vec![("i:x".to_owned(), Err("bad formula".to_owned()))],
        });

        assert!(matches!(
            effects.as_slice(),
            [Effect::InvalidatePreview, Effect::Notify]
        ));
        assert_eq!(model.errors.len(), 1);
        assert!(model.errors[0].contains("bad formula"));
    }

    #[::core::prelude::v1::test]
    fn preview_scroll_moves_the_editor_to_the_same_fraction() {
        let mut model = Model::default();
        let effects = model.update(Msg::Scrolled {
            source: Pane::Preview,
            editor_offset: 0.,
            editor_max: 100.,
            preview_offset: 50.,
            preview_max: 100.,
        });

        assert!(
            effects
                .iter()
                .any(|effect| matches!(effect, Effect::SetEditorOffset(target) if (*target - 50.).abs() < 0.01))
        );
    }
}
