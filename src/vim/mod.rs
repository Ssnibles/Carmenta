//! A small Vim-like modal layer over gpui-base's editor.
//!
//! This covers the motions and operators used while writing notes: hjkl, word
//! and line motion, insert mode, visual and visual-line selection, yank,
//! delete, change, paste and undo. It deliberately stops at the everyday
//! subset; there is no ex command line, macros or registers.
//!
//! Text geometry lives in `motion`, selection ranges in `visual`, and this
//! module owns the modes and key dispatch.

mod motion;
mod visual;

use gpui_kit::component::input::{EditorState, Redo, RopeExt, Undo};
use gpui_kit::*;

use self::motion::{
    after_char, last_line_start, line_end, line_end_with_newline, line_range, line_start,
    motion_target, next_char, offset_at_line_col, prev_char,
};
use self::visual::{replace_ranges, set_ranges, visual_ranges};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Normal,
    Insert,
    Visual,
    VisualLine,
    VisualBlock,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "NORMAL",
            Self::Insert => "INSERT",
            Self::Visual => "VISUAL",
            Self::VisualLine => "V-LINE",
            Self::VisualBlock => "V-BLOCK",
        }
    }
}

/// The modal state. It lives beside the editor because it describes input
/// handling, not document state.
#[derive(Default)]
pub struct Vim {
    pub mode: Mode,
    pending: Option<char>,
    count: Option<usize>,
    yank: String,
    anchor: usize,
    head: usize,
}

impl Vim {
    pub fn reset(&mut self) {
        self.mode = Mode::Normal;
        self.pending = None;
        self.count = None;
    }

    /// Handle one key. Returns true when the key was consumed and must not
    /// reach the text editor.
    pub fn handle_key(
        &mut self,
        event: &KeyDownEvent,
        editor: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let stroke = &event.keystroke;
        let key = stroke.key_char.as_deref().unwrap_or(stroke.key.as_str());
        let modifiers = &stroke.modifiers;

        if self.mode == Mode::Insert {
            if key == "escape" {
                self.mode = Mode::Normal;
                self.pending = None;
                let source = source(editor, cx);
                let cursor = editor.read(cx).cursor();
                let left = prev_char(&source, cursor).unwrap_or(cursor);
                set_cursor(editor, left, window, cx);
                return true;
            }
            return false;
        }

        if modifiers.control || modifiers.alt || modifiers.platform || modifiers.function {
            if modifiers.control && key.eq_ignore_ascii_case("r") {
                redo(window, cx);
                return true;
            }
            if modifiers.control && key.eq_ignore_ascii_case("v") {
                self.enter_visual(Mode::VisualBlock, editor, window, cx);
                return true;
            }
            return false;
        }

        match self.mode {
            Mode::Normal => self.normal(key, editor, window, cx),
            Mode::Visual | Mode::VisualLine | Mode::VisualBlock => {
                self.visual(key, editor, window, cx)
            }
            Mode::Insert => unreachable!("insert mode returned above"),
        }

        true
    }

    fn normal(
        &mut self,
        key: &str,
        editor: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if key == "escape" {
            self.pending = None;
            self.count = None;
            return;
        }

        // A pending operator waits for its second key. The count belongs to
        // that second key, so 2dd deletes two lines.
        if let Some(pending) = self.pending {
            let explicit_count = self.count.is_some();
            let count = self.take_count();
            self.pending = None;
            match (pending, key) {
                ('d', "d") => self.delete_lines(count, editor, window, cx),
                ('y', "y") => self.yank_lines(count, editor, window, cx),
                ('c', "c") => self.change_lines(count, editor, window, cx),
                ('d', motion) if is_motion(motion) => {
                    self.operator_motion('d', motion, count, editor, window, cx)
                }
                ('y', motion) if is_motion(motion) => {
                    self.operator_motion('y', motion, count, editor, window, cx)
                }
                ('c', motion) if is_motion(motion) => {
                    self.operator_motion('c', motion, count, editor, window, cx)
                }
                ('r', key) => self.replace_char(key, editor, window, cx),
                ('g', "g") => {
                    let source = source(editor, cx);
                    let offset = if explicit_count {
                        offset_at_line_col(&source, count.saturating_sub(1), 0).unwrap_or(0)
                    } else {
                        0
                    };
                    set_cursor(editor, offset, window, cx);
                }
                _ => {}
            }
            return;
        }

        if let Some(digit) = key_as_digit(key)
            // A bare 0 is the start-of-line motion, not a count.
            && (digit != 0 || self.count.is_some())
        {
            self.push_digit(digit);
            return;
        }

        // These keys take another key, and keep the count for it.
        if matches!(key, "d" | "y" | "c" | "g" | "r") {
            self.pending = key.chars().next();
            return;
        }

        let explicit_count = self.count.is_some();
        let count = self.take_count();

        match key {
            "h" | "j" | "k" | "l" | "0" | "^" | "$" | "w" | "e" | "b" => {
                let cursor = editor.read(cx).cursor();
                self.move_key(key, cursor, count, editor, window, cx)
            }
            "G" => {
                let source = source(editor, cx);
                let end = if explicit_count {
                    offset_at_line_col(&source, count.saturating_sub(1), 0).unwrap_or(0)
                } else {
                    last_line_start(&source)
                };
                set_cursor(editor, end, window, cx);
            }
            "i" => self.mode = Mode::Insert,
            "a" => {
                let source = source(editor, cx);
                let cursor = editor.read(cx).cursor();
                let next = next_char(&source, cursor).unwrap_or(cursor);
                if next == cursor || source[next..].starts_with('\n') {
                    self.mode = Mode::Insert;
                } else {
                    set_cursor(editor, next, window, cx);
                    self.mode = Mode::Insert;
                }
            }
            "I" => {
                let source = source(editor, cx);
                let cursor = editor.read(cx).cursor();
                set_cursor(editor, line_start(&source, cursor), window, cx);
                self.mode = Mode::Insert;
            }
            "A" => {
                let source = source(editor, cx);
                let cursor = editor.read(cx).cursor();
                set_cursor(editor, line_end(&source, cursor), window, cx);
                self.mode = Mode::Insert;
            }
            "o" => self.open_line(editor, true, window, cx),
            "O" => self.open_line(editor, false, window, cx),
            "v" => self.enter_visual(Mode::Visual, editor, window, cx),
            "V" => self.enter_visual(Mode::VisualLine, editor, window, cx),
            "x" => self.delete_char(false, count, editor, window, cx),
            "X" => self.delete_char(true, count, editor, window, cx),
            "D" => self.delete_to_end(editor, false, window, cx),
            "C" => self.delete_to_end(editor, true, window, cx),
            "s" => {
                self.delete_char(false, 1, editor, window, cx);
                self.mode = Mode::Insert;
            }
            "S" => self.change_lines(1, editor, window, cx),
            "J" => self.join_lines(editor, window, cx),
            "~" => self.toggle_case(editor, window, cx),
            "p" | "P" => self.paste(count, editor, window, cx),
            "u" => undo(window, cx),
            _ => {}
        }
    }
    fn visual(
        &mut self,
        key: &str,
        editor: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if key == "escape" {
            self.exit_visual(editor, window, cx);
            return;
        }

        if let Some(digit) = key_as_digit(key)
            && (digit != 0 || self.count.is_some())
        {
            self.push_digit(digit);
            return;
        }

        let count = self.take_count();

        match key {
            "v" => {
                if self.mode == Mode::Visual {
                    self.exit_visual(editor, window, cx);
                } else {
                    self.mode = Mode::Visual;
                    self.refresh_visual(editor, window, cx);
                }
            }
            "V" => {
                if self.mode == Mode::VisualLine {
                    self.exit_visual(editor, window, cx);
                } else {
                    self.mode = Mode::VisualLine;
                    self.refresh_visual(editor, window, cx);
                }
            }
            "h" | "j" | "k" | "l" | "0" | "^" | "$" | "w" | "e" | "b" => {
                self.move_key(key, self.head, count, editor, window, cx);
                self.head = editor.read(cx).cursor();
                self.refresh_visual(editor, window, cx);
            }
            "G" => {
                let source = source(editor, cx);
                set_cursor(editor, last_line_start(&source), window, cx);
                self.head = editor.read(cx).cursor();
                self.refresh_visual(editor, window, cx);
            }
            "g" => self.pending = Some('g'),
            "d" => {
                self.yank_or_delete_visual(editor, false, window, cx);
                self.mode = Mode::Normal;
            }
            "y" => {
                self.yank_or_delete_visual(editor, true, window, cx);
                self.mode = Mode::Normal;
            }
            "c" => {
                self.yank_or_delete_visual(editor, false, window, cx);
                self.mode = Mode::Insert;
            }
            _ => {
                if self.pending.take() == Some('g') && key == "g" {
                    set_cursor(editor, 0, window, cx);
                    self.head = editor.read(cx).cursor();
                    self.refresh_visual(editor, window, cx);
                }
            }
        }
    }
    fn move_key(
        &mut self,
        key: &str,
        cursor: usize,
        count: usize,
        editor: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let source = source(editor, cx);
        let mut cursor = cursor;
        for _ in 0..count.max(1) {
            cursor = motion_target(&source, cursor, key);
        }
        set_cursor(editor, cursor, window, cx);
    }

    fn push_digit(&mut self, digit: usize) {
        let current = self.count.unwrap_or(0);
        self.count = Some(current.saturating_mul(10).saturating_add(digit));
    }

    fn take_count(&mut self) -> usize {
        self.count.take().unwrap_or(1).max(1)
    }

    pub(crate) fn enter_visual(
        &mut self,
        mode: Mode,
        editor: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.mode = mode;
        self.pending = None;
        self.count = None;
        self.anchor = editor.read(cx).cursor();
        self.head = self.anchor;
        self.refresh_visual(editor, window, cx);
    }

    fn refresh_visual(&mut self, editor: &Entity<EditorState>, window: &mut Window, cx: &mut App) {
        let source = source(editor, cx);
        let cursor = self.head;
        let ranges = visual_ranges(&source, self.anchor, cursor, self.mode);
        set_ranges(editor, ranges, self.head, self.mode, window, cx);
    }

    fn exit_visual(&mut self, editor: &Entity<EditorState>, window: &mut Window, cx: &mut App) {
        set_cursor(editor, self.head, window, cx);
        self.mode = Mode::Normal;
        self.pending = None;
        self.count = None;
    }

    fn delete_char(
        &mut self,
        before: bool,
        count: usize,
        editor: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let source = source(editor, cx);
        let cursor = editor.read(cx).cursor();
        let mut end = cursor;
        for _ in 0..count.max(1) {
            end = if before {
                prev_char(&source, end).unwrap_or(end)
            } else {
                next_char(&source, end)
                    .filter(|offset| !source[*offset..].starts_with('\n'))
                    .unwrap_or(end)
            };
            if end == cursor {
                break;
            }
        }
        let range = if before { end..cursor } else { cursor..end };
        if range.start < range.end {
            replace_range(editor, range, "", window, cx);
        }
    }

    fn delete_to_end(
        &mut self,
        editor: &Entity<EditorState>,
        insert: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let source = source(editor, cx);
        let cursor = editor.read(cx).cursor();
        let end = line_end(&source, cursor);
        if cursor < end {
            replace_range(editor, cursor..end, "", window, cx);
        }
        if insert {
            self.mode = Mode::Insert;
        }
    }

    fn delete_lines(
        &mut self,
        count: usize,
        editor: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let source = source(editor, cx);
        let cursor = editor.read(cx).cursor();
        let range = line_range(&source, cursor, count);
        replace_range(editor, range, "", window, cx);
    }

    fn yank_lines(
        &mut self,
        count: usize,
        editor: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let source = source(editor, cx);
        let cursor = editor.read(cx).cursor();
        let range = line_range(&source, cursor, count);
        self.yank = source[range.clone()].to_owned();
        cx.write_to_clipboard(ClipboardItem::new_string(self.yank.clone()));
        set_cursor(editor, range.start, window, cx);
    }

    fn change_lines(
        &mut self,
        count: usize,
        editor: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.delete_lines(count, editor, window, cx);
        self.mode = Mode::Insert;
    }

    fn open_line(
        &mut self,
        editor: &Entity<EditorState>,
        below: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let source = source(editor, cx);
        let cursor = editor.read(cx).cursor();
        let insert_at = if below {
            line_end(&source, cursor)
        } else {
            line_start(&source, cursor)
        };
        set_cursor(editor, insert_at, window, cx);
        editor.update(cx, |state, cx| {
            state.insert("\n", window, cx);
        });
        if !below {
            let after = editor.read(cx).cursor();
            set_cursor(editor, after.saturating_sub(1), window, cx);
        }
        self.mode = Mode::Insert;
    }

    fn paste(
        &mut self,
        count: usize,
        editor: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.yank.is_empty() {
            return;
        }
        for _ in 0..count.max(1) {
            editor.update(cx, |state, cx| {
                state.insert(self.yank.clone(), window, cx);
            });
        }
    }

    fn operator_motion(
        &mut self,
        op: char,
        key: &str,
        count: usize,
        editor: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let source = source(editor, cx);
        let cursor = editor.read(cx).cursor();
        let target = if matches!(key, "h" | "l" | "w" | "e" | "b") {
            let mut target = cursor;
            for _ in 0..count.max(1) {
                target = motion_target(&source, target, key);
            }
            target
        } else {
            motion_target(&source, cursor, key)
        };
        let range = match key {
            "G" => line_start(&source, cursor)..source.len(),
            "j" | "k" => {
                let start = if key == "k" {
                    line_start(&source, target)
                } else {
                    line_start(&source, cursor)
                };
                line_range(&source, start, count.saturating_add(1))
            }
            "$" => cursor..line_end(&source, cursor),
            "0" => line_start(&source, cursor)..cursor,
            "e" => cursor..after_char(&source, target),
            _ if target < cursor => target..cursor,
            _ => cursor..target,
        };
        if range.start >= range.end {
            return;
        }

        match op {
            'y' => {
                self.yank = source[range.clone()].to_owned();
                cx.write_to_clipboard(ClipboardItem::new_string(self.yank.clone()));
                if matches!(key, "j" | "k" | "G") {
                    set_cursor(editor, range.start, window, cx);
                }
            }
            'd' => {
                replace_range(editor, range.clone(), "", window, cx);
                set_cursor(editor, range.start, window, cx);
            }
            'c' => {
                replace_range(editor, range.clone(), "", window, cx);
                set_cursor(editor, range.start, window, cx);
                self.mode = Mode::Insert;
            }
            _ => {}
        }
    }

    fn replace_char(
        &mut self,
        key: &str,
        editor: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut chars = key.chars();
        let Some(replacement) = chars.next() else {
            return;
        };
        if chars.next().is_some() {
            return;
        }

        let source = source(editor, cx);
        let cursor = editor.read(cx).cursor();
        let Some(end) = next_char(&source, cursor) else {
            return;
        };
        if source[cursor..end].starts_with('\n') {
            return;
        }

        replace_range(editor, cursor..end, &replacement.to_string(), window, cx);
        set_cursor(editor, end, window, cx);
    }

    fn join_lines(&mut self, editor: &Entity<EditorState>, window: &mut Window, cx: &mut App) {
        let source = source(editor, cx);
        let cursor = editor.read(cx).cursor();
        let end = line_end(&source, cursor);
        if end >= source.len() {
            return;
        }

        let next_start = end + 1;
        let next_end = line_end(&source, next_start);
        let next_line = &source[next_start..next_end];
        let indent = next_line.len() - next_line.trim_start().len();
        let replace_end = next_start + indent;
        let replacement = if next_line.trim().is_empty() { "" } else { " " };
        replace_range(editor, end..replace_end, replacement, window, cx);
        set_cursor(editor, end, window, cx);
    }

    fn toggle_case(&mut self, editor: &Entity<EditorState>, window: &mut Window, cx: &mut App) {
        let source = source(editor, cx);
        let cursor = editor.read(cx).cursor();
        let Some(end) = next_char(&source, cursor) else {
            return;
        };
        let Some(ch) = source[cursor..end].chars().next() else {
            return;
        };
        let replacement: String = if ch.is_uppercase() {
            ch.to_lowercase().collect()
        } else {
            ch.to_uppercase().collect()
        };
        replace_range(editor, cursor..end, &replacement, window, cx);
        set_cursor(editor, end, window, cx);
    }

    fn yank_or_delete_visual(
        &mut self,
        editor: &Entity<EditorState>,
        yank_only: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let source = source(editor, cx);
        // Line selections are shown line by line, but yank and delete work on
        // one contiguous block that includes the trailing newline.
        let (ranges, linewise) = if self.mode == Mode::VisualLine {
            let start = line_start(&source, self.anchor.min(self.head));
            let end = line_end_with_newline(&source, self.anchor.max(self.head));
            (std::iter::once(start..end).collect(), true)
        } else {
            (
                visual_ranges(&source, self.anchor, self.head, self.mode),
                false,
            )
        };
        if yank_only {
            self.yank = if linewise {
                source[ranges[0].clone()].to_owned()
            } else {
                ranges
                    .iter()
                    .map(|range| source[range.clone()].to_owned())
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            cx.write_to_clipboard(ClipboardItem::new_string(self.yank.clone()));
            if linewise {
                set_cursor(editor, ranges[0].start, window, cx);
            }
        } else if let Some(start) = ranges.first().map(|range| range.start) {
            replace_ranges(editor, ranges, "", window, cx);
            set_cursor(editor, start, window, cx);
        }
    }
}

fn is_motion(key: &str) -> bool {
    matches!(
        key,
        "h" | "j" | "k" | "l" | "0" | "^" | "$" | "w" | "e" | "b" | "G"
    )
}

fn key_as_digit(key: &str) -> Option<usize> {
    if key.len() == 1 {
        key.parse().ok()
    } else {
        None
    }
}

fn source(editor: &Entity<EditorState>, cx: &App) -> String {
    editor.read(cx).value().to_string()
}

fn set_cursor(editor: &Entity<EditorState>, offset: usize, window: &mut Window, cx: &mut App) {
    editor.update(cx, |state, cx| {
        let position = state
            .text()
            .offset_to_position(offset.min(state.value().len()));
        state.set_cursor_position(position, window, cx);
    });
}

fn replace_range(
    editor: &Entity<EditorState>,
    range: std::ops::Range<usize>,
    text: &str,
    window: &mut Window,
    cx: &mut App,
) {
    editor.update(cx, |state, cx| {
        state.set_selected_range(range, cx);
        state.replace(text, window, cx);
    });
}

fn undo(window: &mut Window, cx: &mut App) {
    window.dispatch_action(Box::new(Undo), cx);
}

fn redo(window: &mut Window, cx: &mut App) {
    window.dispatch_action(Box::new(Redo), cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn mode_labels_are_stable() {
        assert_eq!(Mode::Normal.label(), "NORMAL");
        assert_eq!(Mode::Insert.label(), "INSERT");
        assert_eq!(Mode::VisualLine.label(), "V-LINE");
    }
}
