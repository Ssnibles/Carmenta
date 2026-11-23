//! Element construction for the editor window.
//!
//! The runtime in `runtime.rs` owns events and effects. This module only builds
//! the GPUI tree and the small presentation helpers around it.

use std::rc::Rc;

use gpui_kit::base::{ResizeHandleContext, ResizeHandleRenderer, ResizeHandleState};
use gpui_kit::component::{
    ActiveTheme as _, h_flex, h_resizable,
    input::Editor,
    resizable_panel,
    text::{MarkdownExtensions, TextView},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::math::{MathCache, MathPlugin};
use crate::model::Msg;
use crate::runtime::AppView;
use crate::vim::Mode;
use crate::{ToggleVimMode, VimVisualBlock};

// Surfaces stay local to the window chrome, separate from the semantic theme
// tokens the components use.
const EDITOR_BACKGROUND: u32 = 0x1e1e1e;
const PANEL_BACKGROUND: u32 = 0x181818;
const ERROR_BACKGROUND: u32 = 0x2a1215;
const ERROR_FOREGROUND: u32 = 0xf48771;
const ERROR_BORDER: u32 = 0x5a2a2e;

// Error card: a compact card that expands to a scrollable list.
const ERROR_CARD_WIDTH: f32 = 420.;
const ERROR_CARD_COLLAPSED: f32 = 140.;
const ERROR_CARD_EXPANDED: f32 = 460.;
const ERROR_CARD_BOTTOM: f32 = 40.;

const STATUS_HEIGHT: f32 = 24.;

/// Both panes share one range so neither can be squeezed into an unusable
/// sliver, and neither has a smaller cap than the other.
const PANE_MIN_WIDTH: f32 = 240.;
const PANE_MAX_WIDTH: f32 = 4_000.;
/// A card in the corner, collapsed to a few lines until it is clicked.
fn error_card(app: &AppView, error: String, cx: &mut Context<AppView>) -> AnyElement {
    let theme = cx.theme();
    let mono_font = theme.mono_font_family.clone();
    let muted = theme.muted_foreground;
    let expanded = app.model.error_expanded();
    let count = app.model.errors().len();
    let title = if count == 1 {
        "1 maths error".to_string()
    } else {
        format!("{count} maths errors")
    };

    let body = div()
        .id("maths-error-body")
        .w_full()
        .whitespace_normal()
        .font_family(mono_font)
        .text_sm()
        .text_color(rgb(ERROR_FOREGROUND))
        .child(error);

    let body = if expanded {
        body.flex_1().min_h_0().overflow_y_scroll()
    } else {
        body
    };

    div()
        .id("maths-errors")
        .absolute()
        .right(px(12.))
        .bottom(px(ERROR_CARD_BOTTOM))
        .w(px(ERROR_CARD_WIDTH))
        .max_w(relative(0.92))
        .max_h(if expanded {
            px(ERROR_CARD_EXPANDED)
        } else {
            px(ERROR_CARD_COLLAPSED)
        })
        .overflow_hidden()
        .border_1()
        .border_color(rgb(ERROR_BORDER))
        .bg(rgb(ERROR_BACKGROUND))
        .p_3()
        .flex()
        .flex_col()
        .gap_2()
        .cursor_pointer()
        .on_click(cx.listener(|this, _, _, cx| {
            this.dispatch(Msg::ToggleErrors, cx);
        }))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(ERROR_FOREGROUND))
                        .child(title),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .whitespace_nowrap()
                        .text_color(muted)
                        .child(if expanded {
                            "click to collapse"
                        } else {
                            "click to expand"
                        }),
                ),
        )
        .child(body)
        .into_any_element()
}

pub(crate) fn preview_extensions(cache: &MathCache) -> MarkdownExtensions {
    MarkdownExtensions::default()
        .plugin(MathPlugin::block(cache.clone()))
        .plugin(MathPlugin::inline(cache.clone()))
        .block_surface("note", |_, cx| {
            let colour = cx.theme().info;
            callout("Note", colour, cx)
        })
        .block_surface("tip", |_, cx| {
            let colour = cx.theme().success;
            callout("Tip", colour, cx)
        })
        .block_surface("important", |_, cx| {
            let colour = cx.theme().primary;
            callout("Important", colour, cx)
        })
        .block_surface("warning", |_, cx| {
            let colour = cx.theme().warning;
            callout("Warning", colour, cx)
        })
        .block_surface("caution", |_, cx| {
            let colour = cx.theme().danger;
            callout("Caution", colour, cx)
        })
}

/// A GitHub alert container. The base view appends the quoted blocks after
/// this header, so the title is the only part the container draws itself.
fn callout(title: &'static str, colour: Hsla, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .w_full()
        .border_l_3()
        .border_color(colour)
        .bg(theme.muted)
        .px_3()
        .py_2()
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(colour)
                .child(title),
        )
}

/// The preview is virtualised by wrapped rows, so its true scroll extent is
/// rows × line height. Padding is outside the editor element.
/// A round indicator that appears on hover and stays put while dragging, so a
/// drag does not change the divider's shape under the pointer.
fn resize_appearance() -> ResizeHandleRenderer {
    Rc::new(|handle: &ResizeHandleContext, _window, cx| {
        let theme = cx.theme();
        let active = !matches!(handle.state(), ResizeHandleState::Idle);

        Some(
            div()
                .flex_none()
                .w(px(1.))
                .h_full()
                .flex()
                .items_center()
                .bg(theme.border)
                .when(active, |line| {
                    line.child(
                        div()
                            .w(px(3.))
                            .h(px(32.))
                            .ml(px(-1.))
                            .rounded(px(9999.))
                            .bg(theme.muted_foreground),
                    )
                })
                .into_any_element(),
        )
    })
}

impl Render for AppView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = self;
        // No state is written here. Preview text, reveals and scroll offsets
        // were applied as effects before this render.
        let errors = app.model.errors().join("\n\n");
        let error_card = (!errors.is_empty()).then(|| error_card(app, errors, cx));

        let theme = cx.theme();
        let show_block_caret = app.model.vim_enabled() && app.vim.mode != Mode::Insert;
        let caret_editor = app.editor.clone();
        let caret_width = theme.mono_font_size * 0.62;
        let caret_colour = theme.foreground;

        v_flex()
            .on_action(cx.listener(|this, _: &ToggleVimMode, _, cx| {
                this.dispatch(Msg::ToggleVim, cx);
            }))
            .on_action(cx.listener(|this, _: &VimVisualBlock, window, cx| {
                this.vim_visual_block(window, cx);
            }))
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                h_flex()
                    .h(px(34.))
                    .flex_shrink_0()
                    .items_center()
                    .px_3()
                    .bg(rgb(PANEL_BACKGROUND))
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child("Carmenta"),
                    ),
            )
            .child(
                div().flex_1().min_h_0().child(
                    h_resizable("main-split")
                        .with_handle_appearance(resize_appearance())
                        .child(
                            resizable_panel()
                                .size(px(500.))
                                .size_range(px(PANE_MIN_WIDTH)..px(PANE_MAX_WIDTH))
                                .child(
                                    div()
                                        .id("editor-pane")
                                        .size_full()
                                        .bg(rgb(EDITOR_BACKGROUND))
                                        .when(
                                            app.model.vim_enabled() && app.vim.mode != Mode::Insert,
                                            |pane| pane.key_context("Vim"),
                                        )
                                        .capture_key_down(cx.listener(|this, event, window, cx| {
                                            if this.vim_key(event, window, cx) {
                                                cx.stop_propagation();
                                            }
                                        }))
                                        .child(
                                            div()
                                                .size_full()
                                                .p_4()
                                                .font_family(theme.mono_font_family.clone())
                                                .text_size(theme.mono_font_size)
                                                .child(
                                                    Editor::new(&app.editor)
                                                        .h(relative(1.))
                                                        .p_0()
                                                        .border_0()
                                                        // The completion popup is a zero-size
                                                        // flex child. Without this the input's
                                                        // internal gap shrinks the editor by a
                                                        // few pixels whenever the popup opens.
                                                        .gap(px(0.)),
                                                ),
                                        ),
                                )
                                .child(
                                    canvas(
                                        |_, _, _| (),
                                        move |_, _, window, cx| {
                                            if !show_block_caret {
                                                return;
                                            }
                                            let state = caret_editor.read(cx);
                                            if !state.focus_handle(cx).is_focused(window) {
                                                return;
                                            }
                                            let Some(geometry) = state.prepaint_caret_geometry()
                                            else {
                                                return;
                                            };
                                            let caret = geometry.cursor_bounds();
                                            let scroll = geometry.scroll_offset();
                                            let origin = point(
                                                caret.origin.x + scroll.x,
                                                caret.origin.y + scroll.y,
                                            );
                                            window.paint_quad(fill(
                                                Bounds::new(
                                                    origin,
                                                    size(caret_width, caret.size.height),
                                                ),
                                                caret_colour,
                                            ));
                                        },
                                    )
                                    .absolute()
                                    .inset_0(),
                                ),
                        )
                        .child(
                            resizable_panel()
                                // The initial sizes keep the split near 45/55.
                                // After that both panels scale with the window.
                                .size(px(600.))
                                .size_range(px(PANE_MIN_WIDTH)..px(PANE_MAX_WIDTH))
                                .child(
                                    div().size_full().bg(rgb(PANEL_BACKGROUND)).child(
                                        div().size_full().p_6().child(
                                            TextView::new(app.preview.entity())
                                                .scrollable(true)
                                                .markdown_extensions(app.extensions.clone()),
                                        ),
                                    ),
                                ),
                        ),
                ),
            )
            .child(status_bar(app, cx))
            .when_some(error_card, |this, card| this.child(card))
    }
}

fn status_bar(app: &AppView, cx: &mut Context<AppView>) -> AnyElement {
    let theme = cx.theme();
    let enabled = app.model.vim_enabled();
    let mode = if enabled {
        app.vim.mode.label()
    } else {
        "EDIT"
    };
    let mode_colour = if !enabled {
        theme.info
    } else {
        match app.vim.mode {
            Mode::Insert => theme.success,
            Mode::Visual | Mode::VisualLine | Mode::VisualBlock => theme.warning,
            Mode::Normal => theme.info,
        }
    };
    let (line, column) = status_position(app, cx);

    h_flex()
        .h(px(STATUS_HEIGHT))
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .px_3()
        .bg(rgb(PANEL_BACKGROUND))
        .border_t_1()
        .border_color(theme.border)
        .font_family(theme.mono_font_family.clone())
        .text_xs()
        .child(
            h_flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .px_2()
                        .py_0p5()
                        .bg(mode_colour.opacity(0.15))
                        .text_color(mode_colour)
                        .child(mode),
                )
                .child(
                    div()
                        .text_color(theme.muted_foreground)
                        .child(format!("Ln {line}, Col {column}")),
                )
                .child(
                    div()
                        .id("vim-toggle")
                        .flex()
                        .items_center()
                        .gap_1()
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.dispatch(Msg::ToggleVim, cx);
                        }))
                        .child(
                            div()
                                .w(px(12.))
                                .h(px(12.))
                                .border_1()
                                .border_color(theme.border)
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(enabled, |checkbox| {
                                    checkbox.child(div().w(px(6.)).h(px(6.)).bg(theme.foreground))
                                }),
                        )
                        .child(div().text_color(theme.muted_foreground).child("Vim")),
                ),
        )
        .child(div().text_color(theme.muted_foreground).child("Markdown"))
        .into_any_element()
}

fn status_position(app: &AppView, cx: &App) -> (usize, usize) {
    let editor = app.editor.read(cx);
    let source = editor.value();
    let offset = editor.cursor().min(source.len());
    let before = &source[..offset];
    let line = before.bytes().filter(|byte| *byte == b'\n').count() + 1;
    let column = before
        .rsplit('\n')
        .next()
        .map_or(1, |line| line.chars().count() + 1);
    (line, column)
}
