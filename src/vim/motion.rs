//! Text geometry for the Vim layer.
//!
//! Everything here works on a `&str` and byte offsets, with no editor or GPUI
//! state, so the motions can be tested on their own.

pub(super) fn line_start(source: &str, offset: usize) -> usize {
    source[..offset.min(source.len())]
        .rfind('\n')
        .map_or(0, |index| index + 1)
}

pub(super) fn line_end(source: &str, offset: usize) -> usize {
    let start = line_start(source, offset);
    source[start..]
        .find('\n')
        .map_or(source.len(), |index| start + index)
}

pub(super) fn line_end_with_newline(source: &str, offset: usize) -> usize {
    (line_end(source, offset) + 1).min(source.len())
}

pub(super) fn line_range(source: &str, offset: usize, count: usize) -> std::ops::Range<usize> {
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

pub(super) fn motion_target(source: &str, cursor: usize, key: &str) -> usize {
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

pub(super) fn first_non_blank(source: &str, offset: usize) -> usize {
    let start = line_start(source, offset);
    let end = line_end(source, offset);
    source[start..end]
        .char_indices()
        .find(|(_, ch)| !ch.is_whitespace())
        .map_or(start, |(index, _)| start + index)
}

pub(super) fn after_char(source: &str, offset: usize) -> usize {
    next_char(source, offset)
        .filter(|end| !source[*end..].starts_with('\n'))
        .unwrap_or_else(|| offset + source[offset..].chars().next().map_or(0, char::len_utf8))
}

pub(super) fn next_word_end(source: &str, offset: usize) -> usize {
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

pub(super) fn last_char_in_line(source: &str, offset: usize) -> usize {
    let start = line_start(source, offset);
    let end = line_end(source, offset);
    source[start..end]
        .char_indices()
        .last()
        .map_or(start, |(index, _)| start + index)
}

pub(super) fn last_line_start(source: &str) -> usize {
    source.rfind('\n').map_or(0, |index| index + 1)
}

pub(super) fn prev_char(source: &str, offset: usize) -> Option<usize> {
    source[..offset.min(source.len())]
        .char_indices()
        .last()
        .map(|(index, _)| index)
}

pub(super) fn next_char(source: &str, offset: usize) -> Option<usize> {
    source[offset.min(source.len())..]
        .chars()
        .next()
        .map(|ch| offset + ch.len_utf8())
}

pub(super) fn line_col(source: &str, offset: usize) -> (usize, usize) {
    let start = line_start(source, offset);
    (
        source[..start]
            .bytes()
            .filter(|byte| *byte == b'\n')
            .count(),
        source[start..offset.min(source.len())].chars().count(),
    )
}

pub(super) fn offset_at_line_col(source: &str, line: usize, column: usize) -> Option<usize> {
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

pub(super) fn next_word(source: &str, offset: usize) -> usize {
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

pub(super) fn previous_word(source: &str, offset: usize) -> usize {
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

pub(super) fn class(ch: char) -> u8 {
    if ch.is_whitespace() {
        0
    } else if ch.is_alphanumeric() || ch == '_' {
        1
    } else {
        2
    }
}

pub(super) fn line_start_at(source: &str, line: usize) -> Option<usize> {
    let mut start = 0;
    for _ in 0..line {
        start += source[start..].find('\n')? + 1;
    }
    Some(start)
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
}
