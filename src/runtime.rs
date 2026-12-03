//! Runtime side of the MVU loop.
//!
//! This module turns GPUI events into messages, runs [`crate::model::Model`]
//! transitions, and applies the returned effects to the editor, preview and
//! background compiler. Element construction lives in `view.rs`.

use std::{
    rc::Rc,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use gpui_kit::component::{
    ActiveTheme as _, Theme,
    input::{CompletionProvider, EditorState, InputEvent, TabSize},
    text::MarkdownExtensions,
};
use gpui_kit::*;

use crate::completion::{CARET, TypstCompletion};
use crate::math;
use crate::model::{Effect, Model, Msg, Pane, Scroll};
use crate::preview::Preview;
use crate::view;
use crate::vim::{Mode, Vim};

const DEFAULT_SOURCE: &str = include_str!("welcome.md");

/// Wait for typing to settle before starting compilation.
const DEBOUNCE: Duration = Duration::from_millis(120);
/// The application window: two GPUI entities and the MVU model between them.
pub struct AppView {
    pub(crate) editor: Entity<EditorState>,
    pub(crate) preview: Preview,
    /// Application state. The view reads it, but only `dispatch` mutates it.
    pub(crate) model: Model,
    /// Markdown plugins and callout surfaces, cloned onto each frame's view.
    pub(crate) extensions: MarkdownExtensions,
    /// Bundled Typst compiler. The font book is built once for the app.
    compiler: Arc<Mutex<math::Compiler>>,
    /// Modal state for the optional Vim-like key layer.
    pub(crate) vim: Vim,
    /// The pending debounce and compile. Replacing it cancels the previous
    /// one, so only the latest edit reaches the compiler.
    compile_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl AppView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // The widgets own their text, selection and layout. The model owns the
        // application-level state around them.
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .line_number(false)
                .soft_wrap(true)
                .tab_size(TabSize {
                    tab_size: 2,
                    hard_tabs: false,
                })
                .placeholder("Write Markdown with Typst maths")
                .default_value(DEFAULT_SOURCE)
        });

        let model = Model::default();
        let extensions = view::preview_extensions(model.cache());
        let preview = Preview::new(DEFAULT_SOURCE, cx);

        // The completion popup is GPUI Kit's; this only supplies the source.
        editor.update(cx, |state, cx| {
            state.lsp_mut().completion_provider =
                Some(Rc::new(TypstCompletion) as Rc<dyn CompletionProvider>);
            cx.notify();
        });

        let focus = editor.focus_handle(cx);
        window.defer(cx, move |window, cx| focus.focus(window, cx));

        let edits = cx.subscribe_in(
            &editor,
            window,
            |this, editor, event: &InputEvent, window, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }

                let (source, cursor) = {
                    let editor = editor.read(cx);
                    (editor.value().to_string(), editor.cursor())
                };

                // A completion inserts its snippet with a zero-width caret
                // marker. Remove it on the next tick, outside this event, so the
                // model never sees it. The removal emits its own change, which
                // then dispatches the edit with the caret in place. Removing the
                // marker is a second edit, so the first undo restores it and
                // this handler strips it again before the next undo.
                if source.contains(CARET) {
                    let editor = editor.clone();
                    window.defer(cx, move |window, cx| {
                        let marker = editor.read(cx).value().to_string().find(CARET);
                        if let Some(marker) = marker {
                            editor.update(cx, |state, cx| {
                                state.set_selected_range(marker..marker + CARET.len(), cx);
                                state.replace("", window, cx);
                            });
                        }
                    });
                    return;
                }

                this.dispatch(
                    Msg::Edited {
                        source,
                        cursor,
                        at: Instant::now(),
                    },
                    cx,
                );
            },
        );

        // The editor notifies for both caret moves and scrolling. The adapter
        // decides which message to send; the model does not read widgets.
        let editor_notify = cx.observe(&editor, |this, _, cx| this.on_editor_notify(cx));

        // Wheel scrolling reaches the list's scroll handler below. This observer
        // only covers scrollbar drags, which do not go through that handler.
        let preview_notify = cx.observe(preview.entity(), |this, _, cx| {
            let dragging = this.preview.is_scrollbar_dragging(cx);
            if dragging {
                this.on_preview_scroll(cx);
            }
        });

        let mut view = Self {
            editor,
            preview,
            model,
            extensions,
            compiler: Arc::new(Mutex::new(math::Compiler::new())),
            vim: Vim::default(),
            compile_task: None,
            _subscriptions: vec![edits, editor_notify, preview_notify],
        };

        let wheel_scroll = cx.entity().downgrade();
        view.preview.set_scroll_handler(cx, move |_, cx| {
            wheel_scroll
                .update(cx, |view, cx| view.on_preview_scroll(cx))
                .ok();
        });

        // Start the first compile and place the preview at the first line. The
        // widgets already hold DEFAULT_SOURCE; this fills the model.
        view.dispatch(
            Msg::Edited {
                source: DEFAULT_SOURCE.to_owned(),
                cursor: 0,
                at: Instant::now(),
            },
            cx,
        );
        view
    }

    /// Run one transition, then its effects in order. This is the only place
    /// that changes the model.
    pub(crate) fn dispatch(&mut self, msg: Msg, cx: &mut Context<Self>) {
        let vim_before = self.model.vim_enabled();
        let effects = self.model.update(msg);
        if self.model.vim_enabled() != vim_before {
            self.vim.reset();
            self.update_caret_visibility(cx);
        }
        for effect in effects {
            self.run(effect, cx);
        }
    }

    /// Handle a key in the Vim layer. Returns true when the key must not
    /// reach the editor.
    pub(crate) fn vim_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.model.vim_enabled() {
            return false;
        }
        let mode_before = self.vim.mode;
        let handled = self.vim.handle_key(event, &self.editor, window, cx);
        if handled {
            if self.vim.mode != mode_before {
                self.update_caret_visibility(cx);
            }
            cx.notify();
        }
        handled
    }

    /// Apply an effect to a GPUI entity. All widget, IO and async work lives
    /// here, never in `Model::update` or `render`.
    fn run(&mut self, effect: Effect, cx: &mut Context<Self>) {
        match effect {
            Effect::SetPreviewText(source) => self.preview.set_text(&source, cx),
            Effect::Reveal(cursor) => self.preview.reveal(cursor, cx),
            Effect::InvalidatePreview => self.preview.invalidate(cx),
            Effect::Notify => cx.notify(),
            Effect::Compile {
                generation,
                requests,
            } => self.compile(generation, requests, cx),
            Effect::SetPreviewOffset(target) => self.preview.set_scroll_offset(target, cx),
            Effect::SetEditorOffset(target) => {
                self.editor.update(cx, |state, cx| {
                    state.set_scroll_offset(point(px(0.), -px(target)), cx);
                });
            }
        }
    }

    /// The native caret is a thin bar. Hide it in normal and visual modes so
    /// the view can paint a block instead.
    fn update_caret_visibility(&mut self, cx: &mut Context<Self>) {
        let visible = !self.model.vim_enabled() || self.vim.mode == Mode::Insert;
        let colour = if visible {
            cx.theme().foreground
        } else {
            transparent_black()
        };
        Theme::global_mut(cx).colors.caret = colour;
        cx.notify();
    }

    pub(crate) fn vim_visual_block(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.vim_enabled() && self.vim.mode != Mode::Insert {
            self.vim
                .enter_visual(Mode::VisualBlock, &self.editor, window, cx);
            cx.notify();
            return;
        }

        // The binding also matches insert mode, where ctrl-v should still
        // paste.
        let text = cx.read_from_clipboard().and_then(|item| item.text());
        if let Some(text) = text {
            self.editor.update(cx, |state, cx| {
                state.insert(text, window, cx);
            });
        }
    }

    /// Compile in the background and feed the result back as a message. The
    /// model drops it if a newer edit has happened meanwhile.
    fn compile(&mut self, generation: u64, requests: Vec<math::Request>, cx: &mut Context<Self>) {
        let colour = math::hex(cx.theme().foreground);
        let compiler = self.compiler.clone();
        // Assigning drops the previous handle, which cancels its timer. Without
        // this, every keystroke in a formula would queue a compile on the
        // shared compiler and the newest result would land last.
        self.compile_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DEBOUNCE).await;
            let results = cx
                .background_executor()
                .spawn(async move {
                    compiler
                        .lock()
                        .expect("compiler lock poisoned")
                        .compile_all(&requests, &colour)
                })
                .await;

            this.update(cx, |view, cx| {
                view.dispatch(
                    Msg::MathsCompiled {
                        generation,
                        results,
                    },
                    cx,
                );
            })
            .ok();
        }));
    }

    /// The editor notifies for caret movement and for scrolling. A moved caret
    /// reveals its line; a stationary caret is a scroll and follows the
    /// proportional sync.
    fn on_editor_notify(&mut self, cx: &mut Context<Self>) {
        let (cursor, selecting, editor) = {
            let editor = self.editor.read(cx);
            (
                editor.cursor(),
                !editor.selected_range().is_empty(),
                editor_scroll(editor),
            )
        };

        if cursor != self.model.cursor() {
            self.dispatch(Msg::CursorMoved { cursor, selecting }, cx);
            return;
        }

        let preview = self.preview.scroll(cx);
        self.dispatch(
            Msg::Scrolled {
                source: Pane::Editor,
                editor,
                preview,
                at: Instant::now(),
            },
            cx,
        );
    }

    /// Both wheel scrolling and scrollbar dragging arrive here. The snapshot
    /// carries both panes' offsets so the model can decide without GPUI.
    fn on_preview_scroll(&mut self, cx: &mut Context<Self>) {
        let editor = editor_scroll(self.editor.read(cx));
        let preview = self.preview.scroll(cx);

        self.dispatch(
            Msg::Scrolled {
                source: Pane::Preview,
                editor,
                preview,
                at: Instant::now(),
            },
            cx,
        );
    }
}

fn editor_scroll(editor: &EditorState) -> Scroll {
    Scroll {
        offset: f32::from(-editor.scroll_offset().y),
        max: f32::from(editor_max_scroll(editor)),
    }
}

fn editor_max_scroll(editor: &EditorState) -> Pixels {
    let line_height = editor.line_height().unwrap_or(px(18.));
    let rows = editor.display_map().wrap_row_count() as f32;
    let content = line_height * rows;
    let viewport = editor
        .text_bounds()
        .map(|bounds| bounds.size.height)
        .unwrap_or(px(0.));
    (content - viewport).max(px(0.))
}
