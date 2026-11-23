//! A small Vim-like modal layer over gpui-base's editor.
//!
//! This covers the motions and operators used while writing notes: hjkl, word
//! and line motion, insert mode, visual and visual-line selection, yank,
//! delete, change, paste and undo. It deliberately stops at the everyday
//! subset; there is no ex command line, macros or registers.

use gpui_kit::component::input::{EditorState, Redo, RopeExt, Undo};
use gpui_kit::*;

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
                    self.move_to_offset(editor, offset, window, cx);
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
                self.move_to_offset(editor, end, window, cx);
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
                self.move_to_offset(editor, last_line_start(&source), window, cx);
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
                    self.move_to_offset(editor, 0, window, cx);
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
        self.move_to_offset(editor, cursor, window, cx);
    }

    fn push_digit(&mut self, digit: usize) {
        let current = self.count.unwrap_or(0);
        self.count = Some(current.saturating_mul(10).saturating_add(digit));
    }

    fn take_count(&mut self) -> usize {
        self.count.take().unwrap_or(1).max(1)
    }

    fn move_to_offset(
        &mut self,
        editor: &Entity<EditorState>,
        offset: usize,
        window: &mut Window,
        cx: &mut App,
    ) {
        set_cursor(editor, offset, window, cx);
    }

    pub(crate) fn enter_block(
        &mut self,
        editor: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.enter_visual(Mode::VisualBlock, editor, window, cx);
    }

    fn enter_visual(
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

fn line_start(source: &str, offset: usize) -> usize {
    source[..offset.min(source.len())]
        .rfind('\n')
        .map_or(0, |index| index + 1)
}

fn line_end(source: &str, offset: usize) -> usize {
    let start = line_start(source, offset);
    source[start..]
        .find('\n')
        .map_or(source.len(), |index| start + index)
}

fn line_end_with_newline(source: &str, offset: usize) -> usize {
    (line_end(source, offset) + 1).min(source.len())
}

fn line_range(source: &str, offset: usize, count: usize) -> std::ops::Range<usize> {
    let start = line_start(source, offset);
    let mut end = offset;
    for _ in 0..count.max(1) {
        let next = line_end_with_newline(source, end);
        if next <= end && next >= source.len() {
            break;
        }
        end = next;
        if end >= source.len() {
            break;
        }
    }
    start..end
}

fn motion_target(source: &str, cursor: usize, key: &str) -> usize {
    match key {
        "h" => prev_char(source, cursor).unwrap_or(cursor),
        "l" => next_char(source, cursor)
            .filter(|offset| !source[*offset..].starts_with('\n'))
            .unwrap_or(cursor),
        "j" | "k" => {
            let (line, column) = line_col(source, cursor);
            let line = if key == "j" {
                line + 1
            } else {
                line.saturating_sub(1)
            };
            offset_at_line_col(source, line, column).unwrap_or(cursor)
        }
        "0" => line_start(source, cursor),
        "^" => first_non_blank(source, cursor),
        "$" => last_char_in_line(source, cursor),
        "w" => next_word(source, cursor),
        "e" => next_word_end(source, cursor),
        "b" => previous_word(source, cursor),
        "G" => last_line_start(source),
        _ => cursor,
    }
}

fn first_non_blank(source: &str, offset: usize) -> usize {
    let start = line_start(source, offset);
    let end = line_end(source, offset);
    source[start..end]
        .char_indices()
        .find(|(_, ch)| !ch.is_whitespace())
        .map_or(start, |(index, _)| start + index)
}

fn after_char(source: &str, offset: usize) -> usize {
    next_char(source, offset)
        .filter(|end| !source[*end..].starts_with('\n'))
        .unwrap_or_else(|| offset + source[offset..].chars().next().map_or(0, char::len_utf8))
}

fn next_word_end(source: &str, offset: usize) -> usize {
    let len = source.len();
    if offset >= len {
        return len;
    }

    let mut chars = source[offset..].char_indices().peekable();
    let Some(&(_, first)) = chars.peek() else {
        return len;
    };

    let mut end = offset;
    if !first.is_whitespace() {
        let word_class = class(first);
        for (index, ch) in chars {
            if class(ch) == word_class {
                end = offset + index;
            } else {
                break;
            }
        }
        return end;
    }

    while let Some(&(_, ch)) = chars.peek() {
        if !ch.is_whitespace() {
            break;
        }
        chars.next();
    }
    if let Some(&(_, ch)) = chars.peek() {
        let word_class = class(ch);
        for (index, ch) in chars {
            if class(ch) == word_class {
                end = offset + index;
            } else {
                break;
            }
        }
    }
    end
}

fn last_char_in_line(source: &str, offset: usize) -> usize {
    let start = line_start(source, offset);
    let end = line_end(source, offset);
    source[start..end]
        .char_indices()
        .last()
        .map_or(start, |(index, _)| start + index)
}

fn last_line_start(source: &str) -> usize {
    source.rfind('\n').map_or(0, |index| index + 1)
}

fn prev_char(source: &str, offset: usize) -> Option<usize> {
    source[..offset.min(source.len())]
        .char_indices()
        .last()
        .map(|(index, _)| index)
}

fn next_char(source: &str, offset: usize) -> Option<usize> {
    source[offset.min(source.len())..]
        .chars()
        .next()
        .map(|ch| offset + ch.len_utf8())
}

fn line_col(source: &str, offset: usize) -> (usize, usize) {
    let start = line_start(source, offset);
    (
        source[..start]
            .bytes()
            .filter(|byte| *byte == b'\n')
            .count(),
        source[start..offset.min(source.len())].chars().count(),
    )
}

fn offset_at_line_col(source: &str, line: usize, column: usize) -> Option<usize> {
    let mut start = 0;
    for _ in 0..line {
        let newline = source[start..].find('\n')?;
        start += newline + 1;
    }
    let end = line_end(source, start);
    Some(
        source[start..end]
            .char_indices()
            .nth(column)
            .map_or(end, |(index, _)| start + index),
    )
}

fn next_word(source: &str, offset: usize) -> usize {
    let len = source.len();
    if offset >= len {
        return len;
    }

    let mut chars = source[offset..].char_indices().peekable();
    while let Some((_, ch)) = chars.peek() {
        if ch.is_whitespace() {
            break;
        }
        chars.next();
    }
    while let Some((_, ch)) = chars.peek() {
        if !ch.is_whitespace() {
            break;
        }
        chars.next();
    }

    offset + chars.peek().map_or(len - offset, |(index, _)| *index)
}

fn previous_word(source: &str, offset: usize) -> usize {
    let mut offset = offset.min(source.len());
    while let Some((index, ch)) = source[..offset].char_indices().last() {
        if !ch.is_whitespace() {
            break;
        }
        offset = index;
    }
    let Some((index, ch)) = source[..offset].char_indices().last() else {
        return 0;
    };
    let word_class = class(ch);
    let mut start = index;
    for (index, ch) in source[..offset].char_indices().rev() {
        if class(ch) != word_class {
            break;
        }
        start = index;
    }
    start
}

fn class(ch: char) -> u8 {
    if ch.is_whitespace() {
        0
    } else if ch.is_alphanumeric() || ch == '_' {
        1
    } else {
        2
    }
}

fn visual_ranges(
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

fn line_start_at(source: &str, line: usize) -> Option<usize> {
    let mut start = 0;
    for _ in 0..line {
        start += source[start..].find('\n')? + 1;
    }
    Some(start)
}

fn set_ranges(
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

fn replace_ranges(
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
    fn line_and_column_helpers_round_trip() {
        let source = "abc\ndef\nghi";
        assert_eq!(line_col(source, 5), (1, 1));
        assert_eq!(offset_at_line_col(source, 1, 1), Some(5));
        assert_eq!(line_start(source, 5), 4);
        assert_eq!(line_end(source, 5), 7);
        assert_eq!(last_char_in_line(source, 5), 6);
    }

    #[::core::prelude::v1::test]
    fn word_motions_land_on_word_starts() {
        assert_eq!(next_word("hello world", 0), 6);
        assert_eq!(previous_word("hello world", 6), 0);
        assert_eq!(next_word("one  two", 0), 5);
        assert_eq!(next_word_end("hello world", 0), 4);
        assert_eq!(after_char("hello", 4), 5);
    }

    #[::core::prelude::v1::test]
    fn counts_repeat_motions_and_line_ranges() {
        let source = "a\nb\nc\nd";
        let mut offset = 0;
        for _ in 0..3 {
            offset = motion_target(source, offset, "j");
        }
        assert_eq!(offset, 6);
        assert_eq!(line_range("a\nb\nc\n", 0, 2), 0..4);
    }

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

    #[::core::prelude::v1::test]
    fn mode_labels_are_stable() {
        assert_eq!(Mode::Normal.label(), "NORMAL");
        assert_eq!(Mode::Insert.label(), "INSERT");
        assert_eq!(Mode::VisualLine.label(), "V-LINE");
    }
}
