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

/// Offsets and extents closer than this count as unchanged.
const SCROLL_EPSILON: f32 = 1.;

/// A scroll extent smaller than this has not been measured yet.
const UNMEASURED_EXTENT: f32 = 0.5;

/// How far an applied editor offset may land from the requested one.
const PENDING_TOLERANCE: f32 = 2.;

/// Which pane produced a scroll message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Editor,
    Preview,
}

/// One pane's scroll position and extent, in logical pixels from the top.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scroll {
    pub offset: f32,
    pub max: f32,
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
    /// A pane scrolled. The snapshots and timestamp let the model decide
    /// without reading GPUI entities or the clock itself.
    Scrolled {
        source: Pane,
        editor: Scroll,
        preview: Scroll,
        at: Instant,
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
#[derive(Default)]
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
    scroll: ScrollSync,
}

/// Scroll bookkeeping for the proportional sync.
#[derive(Default)]
struct ScrollSync {
    editor: f32,
    preview: f32,
    preview_extent: f32,
    /// An editor offset requested by a preview scroll. The editor applies it
    /// after a layout, so the next notification is not a user scroll.
    pending_editor: Option<f32>,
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
                editor,
                preview,
                at,
            } => self.scrolled(source, editor, preview, at),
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
        editor: Scroll,
        preview: Scroll,
        at: Instant,
    ) -> Vec<Effect> {
        // A preview scroll sets the editor's offset, which lands after a
        // layout. The first editor notification arrives before that, so ignore
        // it until the requested offset is actually in effect.
        if source == Pane::Editor
            && let Some(pending) = self.scroll.pending_editor
        {
            let changed = (editor.offset - self.scroll.editor).abs() > SCROLL_EPSILON;
            self.scroll.preview = preview.offset;
            self.scroll.preview_extent = preview.max;

            if !changed && (editor.offset - pending).abs() > PENDING_TOLERANCE {
                self.scroll.editor = editor.offset;
                return Vec::new();
            }

            self.scroll.pending_editor = None;
            self.scroll.editor = editor.offset;

            let Some(target) = target(editor.offset, editor.max, preview.max) else {
                return Vec::new();
            };
            self.scroll.preview = target;
            return vec![Effect::SetPreviewOffset(target)];
        }

        // Typing can move the editor to reveal the caret. The caret reveal
        // handles the preview; proportional sync must not drag it along.
        if source == Pane::Editor
            && self
                .last_edit
                .is_some_and(|edit| at.saturating_duration_since(edit) < EDIT_GRACE)
        {
            self.scroll.editor = editor.offset;
            self.scroll.preview = preview.offset;
            self.scroll.preview_extent = preview.max;
            return Vec::new();
        }

        let editor_changed = (editor.offset - self.scroll.editor).abs() > SCROLL_EPSILON;
        let preview_changed = (preview.offset - self.scroll.preview).abs() > SCROLL_EPSILON;
        // A reflow moves the preview without the user scrolling. Only a change
        // in extent can tell the two apart.
        let preview_reflowed = self.scroll.preview_extent > UNMEASURED_EXTENT
            && (preview.max - self.scroll.preview_extent).abs() > SCROLL_EPSILON;

        self.scroll.editor = editor.offset;
        self.scroll.preview = preview.offset;
        self.scroll.preview_extent = preview.max;

        match source {
            Pane::Editor if editor_changed => {
                let Some(target) = target(editor.offset, editor.max, preview.max) else {
                    return Vec::new();
                };
                self.scroll.preview = target;
                vec![Effect::SetPreviewOffset(target)]
            }
            Pane::Preview if preview_changed && !preview_reflowed => {
                let Some(target) = target(preview.offset, preview.max, editor.max) else {
                    return Vec::new();
                };
                self.scroll.pending_editor = Some(target);
                vec![Effect::SetEditorOffset(target)]
            }
            _ => Vec::new(),
        }
    }
}

/// Progress in one pane as an offset in the other, when both have a range.
fn target(offset: f32, from_max: f32, to_max: f32) -> Option<f32> {
    if from_max <= SCROLL_EPSILON || to_max <= SCROLL_EPSILON {
        return None;
    }
    Some(to_max * (offset / from_max).clamp(0., 1.))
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

    fn scroll(source: Pane, editor: (f32, f32), preview: (f32, f32), at: Instant) -> Msg {
        Msg::Scrolled {
            source,
            editor: Scroll {
                offset: editor.0,
                max: editor.1,
            },
            preview: Scroll {
                offset: preview.0,
                max: preview.1,
            },
            at,
        }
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
        let effects = model.update(scroll(
            Pane::Preview,
            (0., 100.),
            (50., 100.),
            Instant::now(),
        ));

        assert!(
            effects
                .iter()
                .any(|effect| matches!(effect, Effect::SetEditorOffset(target) if (*target - 50.).abs() < 0.01))
        );
    }

    #[::core::prelude::v1::test]
    fn editor_scroll_during_the_edit_grace_is_ignored() {
        let mut model = Model::default();
        let now = Instant::now();
        model.update(Msg::Edited {
            source: "Text".to_owned(),
            cursor: 0,
            at: now,
        });

        let during = model.update(scroll(
            Pane::Editor,
            (0., 100.),
            (0., 100.),
            now + EDIT_GRACE / 2,
        ));
        assert!(during.is_empty());

        let after = model.update(scroll(
            Pane::Editor,
            (50., 100.),
            (0., 100.),
            now + EDIT_GRACE * 2,
        ));
        assert!(
            after
                .iter()
                .any(|effect| matches!(effect, Effect::SetPreviewOffset(target) if (*target - 50.).abs() < 0.01))
        );
    }

    #[::core::prelude::v1::test]
    fn the_first_editor_notification_after_a_preview_scroll_is_ignored() {
        let mut model = Model::default();
        let now = Instant::now();
        model.update(scroll(Pane::Preview, (0., 100.), (50., 100.), now));

        // The requested offset has not been applied yet, so the editor still
        // reports its old position.
        let early = model.update(scroll(Pane::Editor, (0., 100.), (50., 100.), now));
        assert!(early.is_empty());

        let applied = model.update(scroll(Pane::Editor, (50., 100.), (50., 100.), now));
        assert!(
            applied
                .iter()
                .any(|effect| matches!(effect, Effect::SetPreviewOffset(target) if (*target - 50.).abs() < 0.01))
        );
    }
}
