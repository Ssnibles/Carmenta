//! The preview pane and the seam around gpui-base's `TextView`.
//!
//! Runtime code talks to this wrapper instead of `TextViewState` directly.
//! Replacing the Markdown renderer means implementing these methods, not
//! touching the model or the event loop.

use std::ops::Range;

use gpui_kit::component::text::TextViewState;
use gpui_kit::*;

/// A pane's scroll position, in logical pixels from the top.
#[derive(Clone, Copy, Default)]
pub struct Scroll {
    pub offset: f32,
    pub max: f32,
}

/// The rendered Markdown pane.
pub struct Preview {
    state: Entity<TextViewState>,
}

impl Preview {
    pub fn new(source: &str, cx: &mut App) -> Self {
        Self {
            state: cx.new(|cx| TextViewState::markdown(source, cx)),
        }
    }

    /// The underlying state, used by the view to build the `TextView` element.
    pub fn entity(&self) -> &Entity<TextViewState> {
        &self.state
    }

    pub fn set_text(&self, source: &str, cx: &mut App) {
        self.state
            .update(cx, |state, cx| state.set_text(source, cx));
    }

    /// Scroll the preview to the source line containing `cursor`.
    pub fn reveal(&self, cursor: usize, cx: &mut App) {
        self.state.update(cx, |state, cx| {
            // `reveal_range` indexes rendered text, so convert the source line
            // first. Blank lines and markers try nearby lines.
            let rendered = state.rendered_text();
            for line in source_lines_at(rendered.source(), cursor) {
                if let Some(range) = rendered.range_for_source(line) {
                    let _ = state.reveal_range(range, cx);
                    break;
                }
            }
        });
    }

    /// Re-measure inline images after new SVGs arrive.
    pub fn invalidate(&self, cx: &mut App) {
        self.state
            .update(cx, |state, cx| state.invalidate_inline_layout(cx));
    }

    pub fn scroll(&self, cx: &App) -> Scroll {
        let list = self.state.read(cx).list_state();
        Scroll {
            offset: f32::from(-list.scroll_px_offset_for_scrollbar().y),
            max: f32::from(list.max_offset_for_scrollbar().y),
        }
    }

    pub fn is_scrollbar_dragging(&self, cx: &App) -> bool {
        self.state.read(cx).list_state().is_scrollbar_dragging()
    }

    pub fn set_scroll_offset(&self, target: f32, cx: &mut App) {
        self.state.update(cx, |state, cx| {
            state
                .list_state()
                .set_offset_from_scrollbar(point(px(0.), -px(target)));
            cx.notify();
        });
    }

    /// Install the handler for wheel and trackpad scrolling. Scrollbar drags
    /// are reported separately through the preview observer.
    pub fn set_scroll_handler<F>(&self, cx: &App, mut handler: F)
    where
        F: FnMut(&mut Window, &mut App) + 'static,
    {
        self.state
            .read(cx)
            .list_state()
            .set_scroll_handler(move |_, window, cx| handler(window, cx));
    }
}

/// Non-empty source lines near `cursor`, the cursor's line first, then the
/// following and preceding lines. A blank line or a marker that renders no
/// text has nothing for `range_for_source` to map, so the next line is used.
fn source_lines_at(source: &str, cursor: usize) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    if source.is_empty() {
        return lines;
    }

    let cursor = cursor.min(source.len());
    let start = source[..cursor].rfind('\n').map_or(0, |index| index + 1);
    let end = source[cursor..]
        .find('\n')
        .map_or(source.len(), |index| cursor + index);

    let mut push = |start: usize, end: usize| {
        if start < end && !source[start..end].trim().is_empty() {
            lines.push(start..end);
        }
    };

    push(start, end);

    const NEARBY_LINES: usize = 8;

    let mut next = end;
    let mut forward = 0;
    while next < source.len() && forward < NEARBY_LINES {
        forward += 1;
        let line_start = next + 1;
        let line_end = source[line_start..]
            .find('\n')
            .map_or(source.len(), |index| line_start + index);
        push(line_start, line_end);
        next = line_end;
    }

    let mut previous = start;
    let mut backward = 0;
    while previous > 0 && backward < NEARBY_LINES {
        backward += 1;
        let line_end = previous - 1;
        let line_start = source[..line_end].rfind('\n').map_or(0, |index| index + 1);
        push(line_start, line_end);
        previous = line_start;
    }

    lines
}
