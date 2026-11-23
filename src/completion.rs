//! Typst maths and Markdown completion for the editor.
//!
//! gpui-base owns the popup, keyboard handling and selection. This module builds
//! the candidate list, chooses Typst or Markdown from the cursor context, and
//! ranks candidates with frizbee. The static entries live in `data`.

use std::sync::OnceLock;

use frizbee::{Config, Matcher};
use gpui_kit::component::input::{CompletionProvider, Rope};
use gpui_kit::*;
use lsp_types::{
    CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse, CompletionTextEdit,
    Position, Range, TextEdit,
};
use typst::LibraryExt;

mod data;

use data::{Entry, MARKDOWN_ENTRIES, TYPST_COMMANDS};

/// The menu never needs more than this. Typing narrows the list quickly.
const MAX_ITEMS: usize = 50;

/// A candidate already resolved to owned strings, so it can outlive the
/// static table and the document's `#let` names.
#[derive(Clone)]
struct Candidate {
    label: String,
    /// Text frizbee matches against and the menu highlights. It can differ
    /// from the label, for example `sol` for the label `#sol`.
    filter: String,
    /// Text inserted when the item is accepted. This is the Markdown that a
    /// command such as `h1` should produce.
    insert: String,
    kind: CompletionItemKind,
    detail: &'static str,
}

/// The completion source installed on the editor.
#[derive(Default)]
pub struct TypstCompletion;

impl CompletionProvider for TypstCompletion {
    fn is_completion_trigger(&self, _offset: usize, new_text: &str, _cx: &mut App) -> bool {
        // Be permissive here. `complete` decides from the cursor context and
        // returns an empty list when there is nothing to offer.
        new_text.chars().last().is_some_and(|ch| {
            ch.is_alphanumeric() || matches!(ch, '#' | '\\' | '.' | '_' | '-' | ':')
        })
    }

    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        trigger: CompletionContext,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Task<anyhow::Result<CompletionResponse>> {
        // Completion is cheap enough to run on the UI thread: the document is
        // small and frizbee only scans the static candidate list.
        let text = text.to_string();
        let items = complete(&text, offset, trigger.trigger_character.as_deref());
        Task::ready(Ok(CompletionResponse::Array(items)))
    }
}

/// Build the menu items for the current cursor position.
///
/// `complete` is separated from the GPUI trait so the source and its context
/// rules can be tested without a window.
fn complete(text: &str, offset: usize, trigger: Option<&str>) -> Vec<CompletionItem> {
    let offset = offset.min(text.len());
    let start = word_start(text, offset);
    let in_math = math_mode_at(text, offset).is_some();

    let query = trigger
        .filter(|query| !query.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| text[start..offset].to_owned());
    let needle = query
        .trim()
        .trim_start_matches('#')
        .trim_start_matches('\\')
        .trim();

    let candidates = candidates(text, in_math);
    if candidates.is_empty() {
        return Vec::new();
    }

    let selected: Vec<usize> = if needle.is_empty() {
        (0..candidates.len()).collect()
    } else {
        // frizbee scores the whole list at once. It handles the fuzzy part;
        // the menu handles painting and keyboard selection.
        let haystacks: Vec<&str> = candidates.iter().map(|item| item.filter.as_str()).collect();
        let mut matcher = Matcher::new(needle, &Config::default());
        matcher
            .match_list(&haystacks)
            .into_iter()
            .map(|matched| matched.index as usize)
            .collect()
    };

    // Replacing the query, rather than inserting at the cursor, is what makes
    // `h1` become `# ` and `#so` become `#sol`.
    let range = Range {
        start: position_at(text, start),
        end: position_at(text, offset),
    };

    selected
        .into_iter()
        .take(MAX_ITEMS)
        .filter_map(|index| candidates.get(index))
        .enumerate()
        .map(|(rank, candidate)| CompletionItem {
            label: candidate.label.clone(),
            kind: Some(candidate.kind),
            detail: Some(candidate.detail.to_string()),
            filter_text: Some(candidate.filter.clone()),
            sort_text: Some(format!("{rank:04}")),
            text_edit: Some(CompletionTextEdit::Edit(TextEdit {
                range,
                new_text: candidate.insert.clone(),
            })),
            ..Default::default()
        })
        .collect()
}

/// Typst completions inside maths; Markdown commands outside it.
fn candidates(text: &str, in_math: bool) -> Vec<Candidate> {
    let mut candidates = Vec::new();
    let mut seen = std::collections::HashSet::new();

    if in_math {
        for name in let_names(text) {
            if seen.insert(format!("#{name}")) {
                candidates.push(Candidate {
                    label: format!("#{name}"),
                    filter: name.clone(),
                    insert: format!("#{name}"),
                    kind: CompletionItemKind::VARIABLE,
                    detail: "let",
                });
            }
        }

        for candidate in typst_math_candidates() {
            if seen.insert(candidate.label.clone()) {
                candidates.push(candidate.clone());
            }
        }

        for entry in TYPST_COMMANDS {
            if seen.insert(entry.label.to_string()) {
                candidates.push(candidate(entry));
            }
        }
    } else {
        for entry in MARKDOWN_ENTRIES {
            if seen.insert(entry.label.to_string()) {
                candidates.push(candidate(entry));
            }
        }
    }

    candidates
}

/// The complete Typst maths namespace, generated from the bundled Typst
/// library. This is the same source tinymist exposes through its LSP.
fn typst_math_candidates() -> &'static [Candidate] {
    static CANDIDATES: OnceLock<Vec<Candidate>> = OnceLock::new();
    CANDIDATES.get_or_init(|| {
        let library = typst::Library::builder().build();
        let mut candidates: Vec<Candidate> = library
            .math
            .scope()
            .iter()
            .map(|(name, _)| Candidate {
                label: name.to_string(),
                filter: name.to_string(),
                insert: name.to_string(),
                kind: CompletionItemKind::FUNCTION,
                detail: "Typst maths",
            })
            .collect();
        candidates.sort_by(|left, right| left.label.cmp(&right.label));
        candidates
    })
}

fn candidate(entry: &Entry) -> Candidate {
    Candidate {
        label: entry.label.to_string(),
        filter: entry.filter.to_string(),
        insert: entry.insert.to_string(),
        kind: entry.kind,
        detail: entry.detail,
    }
}

/// Convert a UTF-8 byte offset to the line and UTF-16 column LSP expects.
fn position_at(text: &str, offset: usize) -> Position {
    let before = &text[..offset];
    let line = before.bytes().filter(|byte| *byte == b'\n').count() as u32;
    let line_start = before.rfind('\n').map_or(0, |index| index + 1);
    let character = before[line_start..].encode_utf16().count() as u32;
    Position::new(line, character)
}

/// `#let name` definitions, which are usable in maths as `#name`.
fn let_names(text: &str) -> Vec<String> {
    let mut names: Vec<String> = text
        .lines()
        .filter_map(|line| {
            let rest = line.trim_start().strip_prefix("#let")?.trim_start();
            // Destructuring, `#let (a, b) = ...`, has no single name to offer.
            if rest.starts_with('(') {
                return None;
            }
            let name: String = rest
                .chars()
                .take_while(|ch| ch.is_alphanumeric() || *ch == '_' || *ch == '-')
                .collect();
            (!name.is_empty()).then_some(name)
        })
        .collect();

    names.sort();
    names.dedup();
    names
}

/// The start of the word before the cursor, including any `#`, dot or
/// backslash that belongs to it.
fn word_start(text: &str, offset: usize) -> usize {
    text[..offset]
        .char_indices()
        .rev()
        .take_while(|(_, ch)| {
            ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.' | '#' | '\\' | ':')
        })
        .last()
        .map_or(offset, |(index, _)| index)
}

/// Whether the cursor is inside a `$ ... $` or `$$ ... $$` block, skipping
/// fenced code, inline code and escaped dollars.
fn math_mode_at(text: &str, offset: usize) -> Option<MathMode> {
    let offset = offset.min(text.len());
    let mut mode: Option<MathMode> = None;
    let mut in_fence = false;
    let mut in_code = false;
    let mut line_start = 0;

    for line in text[..offset].split_inclusive('\n') {
        let line_end = line_start + line.len();
        let trimmed = line.trim_start();
        // A fence line toggles the fence and is never searched for dollars.
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            in_code = false;
            line_start = line_end;
            continue;
        }
        if in_fence {
            line_start = line_end;
            continue;
        }

        let mut index = line_start;
        let limit = line_end.min(offset);
        while index < limit {
            let ch = text[index..]
                .chars()
                .next()
                .expect("index is a char boundary");
            // Backticks make inline code, where dollars are literal.
            if ch == '`' {
                in_code = !in_code;
                index += ch.len_utf8();
                continue;
            }
            if ch == '$' && !in_code && !escaped(text, index) {
                match mode {
                    // Both dollars of an opening or closing display fence are
                    // consumed together; reading them separately makes the
                    // second one look like an inline opener.
                    None if text[index..].starts_with("$$") => {
                        mode = Some(MathMode::Display);
                        index += 2;
                        continue;
                    }
                    None => mode = Some(MathMode::Inline),
                    Some(MathMode::Display) if text[index..].starts_with("$$") => {
                        mode = None;
                        index += 2;
                        continue;
                    }
                    Some(MathMode::Display) => {}
                    Some(MathMode::Inline) => mode = None,
                }
            }
            index += ch.len_utf8();
        }
        line_start = line_end;
    }

    mode
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MathMode {
    Inline,
    Display,
}

fn escaped(text: &str, index: usize) -> bool {
    // An odd number of preceding backslashes escapes the dollar.
    let mut backslashes = 0;
    let mut cursor = index;
    while cursor > 0 && text.as_bytes()[cursor - 1] == b'\\' {
        backslashes += 1;
        cursor -= 1;
    }
    backslashes % 2 == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn finds_the_cursor_inside_inline_and_display_maths() {
        assert_eq!(math_mode_at("text $al", 8), Some(MathMode::Inline));
        assert_eq!(math_mode_at("text $al$", 8), Some(MathMode::Inline));
        assert_eq!(math_mode_at("text $al$ more", 12), None);
        assert_eq!(math_mode_at("$$\n#let x\n#so", 15), Some(MathMode::Display));
    }

    #[::core::prelude::v1::test]
    fn skips_code_and_escaped_dollars() {
        assert_eq!(math_mode_at("`$x$` $al", 9), Some(MathMode::Inline));
        assert_eq!(math_mode_at("\\$al", 4), None);
        assert_eq!(math_mode_at("```\n$al\n```\n", 11), None);
    }

    #[::core::prelude::v1::test]
    fn closes_the_fixtures_display_blocks() {
        let text = include_str!("../tests/fixtures/preview.md");
        let inside = text.find("sum_(i=1)^n").expect("sum");
        assert_eq!(math_mode_at(text, inside), Some(MathMode::Display));

        let after = text.find("## Code Blocks").expect("code blocks");
        assert_eq!(math_mode_at(text, after), None);
    }

    #[::core::prelude::v1::test]
    fn reads_let_names() {
        let names = let_names("#let x = 10\n#let sol = x + 1\n#let (a, b) = pair");
        assert_eq!(names, vec!["sol".to_string(), "x".to_string()]);
    }

    #[::core::prelude::v1::test]
    fn typst_math_source_comes_from_the_library() {
        let candidates = typst_math_candidates();
        assert!(candidates.iter().any(|candidate| candidate.label == "sum"));
        assert!(
            candidates
                .iter()
                .any(|candidate| candidate.label == "alpha")
        );
    }

    #[::core::prelude::v1::test]
    fn completes_symbols_and_let_names_inside_maths() {
        let text = "$$\n#let sol = 1\n#so";
        let items = complete(text, text.len(), Some("#so"));
        assert!(items.iter().any(|item| item.label == "#sol"));

        let items = complete(text, text.len(), Some("sq"));
        assert!(items.iter().any(|item| item.label == "sqrt"));
    }

    #[::core::prelude::v1::test]
    fn stays_quiet_in_the_middle_of_prose() {
        let text = "This is prose with pro";
        assert!(complete(text, text.len(), Some("pro")).is_empty());
    }

    #[::core::prelude::v1::test]
    fn offers_markdown_commands_anywhere_in_prose() {
        let text = "some bo";
        let items = complete(text, text.len(), Some("bo"));
        assert!(items.iter().any(|item| item.label == "bold"));

        let text = "some h1";
        let items = complete(text, text.len(), Some("h1"));
        assert!(items.iter().any(|item| item.label == "h1"));

        let text = "some inlinemath";
        let items = complete(text, text.len(), Some("inlinemath"));
        assert!(items.iter().any(|item| item.label == "inlinemath"));
    }

    #[::core::prelude::v1::test]
    fn does_not_offer_typst_outside_maths() {
        let text = "some sqrt";
        let items = complete(text, text.len(), Some("sqrt"));
        assert!(!items.iter().any(|item| item.label == "sqrt"));
    }

    #[::core::prelude::v1::test]
    fn completes_markdown_commands() {
        let items = complete("h1", 2, Some("h1"));
        let h1 = items.iter().find(|item| item.label == "h1").expect("h1");
        let CompletionTextEdit::Edit(edit) = h1.text_edit.clone().expect("edit") else {
            panic!("expected a plain text edit");
        };
        assert_eq!(edit.new_text, "# ");

        let items = complete("list", 4, Some("list"));
        assert!(items.iter().any(|item| item.label == "list"));

        let text = "some prose h1";
        let items = complete(text, text.len(), Some("h1"));
        assert!(items.iter().any(|item| item.label == "h1"));

        let items = complete("mathblock", 9, Some("mathblock"));
        let mathblock = items
            .iter()
            .find(|item| item.label == "mathblock")
            .expect("mathblock");
        let CompletionTextEdit::Edit(edit) = mathblock.text_edit.clone().expect("edit") else {
            panic!("expected a plain text edit");
        };
        assert_eq!(edit.new_text, "$$\n\n$$");
    }
}
