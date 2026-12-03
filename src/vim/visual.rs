//! Visual selection ranges for the Vim layer.
//!
//! The ranges come from the same text geometry as the motions; this module
//! turns them into editor selections and edits.

use gpui_kit::component::input::EditorState;
use gpui_kit::*;

use super::Mode;
use super::motion::{line_col, line_end, line_start_at, offset_at_line_col};

pub(super) fn visual_ranges(
    source: &str,
    anchor: usize,
    head: usize,
    mode: Mode,
) -> Vec<std::ops::Range<usize>> {
    match mode {
        Mode::Visual => {
            let (start, end) = if anchor <= head {
                (anchor, head)
            } else {
                (head, anchor)
            };
            std::iter::once(start..end).collect()
        }
        Mode::VisualLine => {
            let (anchor_line, _) = line_col(source, anchor);
            let (head_line, _) = line_col(source, head);
            let (first, last) = if anchor_line <= head_line {
                (anchor_line, head_line)
            } else {
                (head_line, anchor_line)
            };
            (first..=last)
                .filter_map(|line| {
                    let start = line_start_at(source, line)?;
                    Some(start..line_end(source, start))
                })
                .collect()
        }
        Mode::VisualBlock => {
            let (anchor_line, anchor_col) = line_col(source, anchor);
            let (head_line, head_col) = line_col(source, head);
            let (first, last) = if anchor_line <= head_line {
                (anchor_line, head_line)
            } else {
                (head_line, anchor_line)
            };
            let (left, right) = if anchor_col <= head_col {
                (anchor_col, head_col)
            } else {
                (head_col, anchor_col)
            };

            (first..=last)
                .filter_map(|line| {
                    let start = line_start_at(source, line)?;
                    let end = line_end(source, start);
                    let from = offset_at_line_col(source, line, left)
                        .unwrap_or(end)
                        .min(end);
                    let to = offset_at_line_col(source, line, right + 1)
                        .unwrap_or(end)
                        .min(end);
                    (from < to).then_some(from..to)
                })
                .collect()
        }
        Mode::Normal | Mode::Insert => Vec::new(),
    }
}

pub(super) fn set_ranges(
    editor: &Entity<EditorState>,
    mut ranges: Vec<std::ops::Range<usize>>,
    head: usize,
    mode: Mode,
    _window: &mut Window,
    cx: &mut App,
) {
    if ranges.is_empty() {
        return;
    }

    // The active selection is the row or character under the caret. Making it
    // first keeps the caret on the side the user is moving, and fixed V and
    // ctrl-v jumping to the end of the range when they started.
    let active = ranges
        .iter()
        .position(|range| range.start <= head && head <= range.end)
        .unwrap_or(0);
    let active = ranges.remove(active);
    let cursor_at_start = mode == Mode::VisualLine || head <= active.start;

    editor.update(cx, |state, cx| {
        state.set_selected_range_with_direction(active, cursor_at_start, cx);
        for range in ranges {
            state.add_selection(range, cx);
        }
    });
}

pub(super) fn replace_ranges(
    editor: &Entity<EditorState>,
    ranges: Vec<std::ops::Range<usize>>,
    text: &str,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(first) = ranges.first().cloned() else {
        return;
    };
    editor.update(cx, |state, cx| {
        state.set_selected_range(first, cx);
        for range in ranges.iter().skip(1) {
            state.add_selection(range.clone(), cx);
        }
        state.replace(text, window, cx);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn visual_line_selects_each_line() {
        assert_eq!(
            visual_ranges("abc\ndef\n", 0, 6, Mode::VisualLine),
            vec![0..3, 4..7]
        );
    }

    #[::core::prelude::v1::test]
    fn visual_block_selects_the_same_columns() {
        assert_eq!(
            visual_ranges("abc\ndef\n", 0, 6, Mode::VisualBlock),
            vec![0..3, 4..7]
        );
    }
}
