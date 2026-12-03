//! Completion snippets loaded from `snippets.toml`.
//!
//! The data file is embedded at build time, so adding an entry needs a rebuild
//! but no Rust change. `<|>` marks where the caret lands after insertion.

use std::sync::OnceLock;

use lsp_types::CompletionItemKind;
use serde::Deserialize;

use super::Candidate;

/// The placeholder in the data file for the caret position.
const CARET_PLACEHOLDER: &str = "<|>";

/// The zero-width marker written into the editor for a snippet caret.
///
/// The runtime removes it and moves the caret there before the change reaches
/// the model, so it never appears in the document.
pub(crate) const CARET: &str = "\u{200B}";

/// The snippet lists, resolved once from the data file.
pub(super) struct Catalog {
    pub(super) typst: Vec<Candidate>,
    pub(super) markdown: Vec<Candidate>,
}

pub(super) fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let data: Data = toml::from_str(include_str!("snippets.toml"))
            .expect("completion snippets are valid TOML");
        Catalog {
            typst: data
                .typst
                .into_iter()
                .map(|snippet| snippet.candidate(CompletionItemKind::KEYWORD))
                .collect(),
            markdown: data
                .markdown
                .into_iter()
                .map(|snippet| snippet.candidate(CompletionItemKind::SNIPPET))
                .collect(),
        }
    })
}

#[derive(Deserialize)]
struct Data {
    #[serde(default)]
    typst: Vec<Snippet>,
    #[serde(default)]
    markdown: Vec<Snippet>,
}

#[derive(Deserialize)]
struct Snippet {
    label: String,
    /// Text frizbee matches against. Defaults to the label.
    #[serde(default)]
    filter: Option<String>,
    /// Text inserted on accept. Defaults to the label; `<|>` marks the caret.
    #[serde(default)]
    insert: Option<String>,
    detail: String,
}

impl Snippet {
    fn candidate(self, kind: CompletionItemKind) -> Candidate {
        let filter = self.filter.unwrap_or_else(|| self.label.clone());
        let insert = self
            .insert
            .as_deref()
            .unwrap_or(&self.label)
            .replace(CARET_PLACEHOLDER, CARET);
        Candidate {
            label: self.label,
            filter,
            insert,
            kind,
            detail: self.detail,
        }
    }
}
