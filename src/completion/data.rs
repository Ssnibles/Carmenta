//! Static completion entries for Typst maths and Markdown commands.

use lsp_types::CompletionItemKind;

/// One candidate in the menu.
#[derive(Clone, Copy)]
pub(super) struct Entry {
    pub(super) label: &'static str,
    pub(super) filter: &'static str,
    /// The text inserted on accept. Markdown commands differ from their label:
    /// `h1` inserts `# `, for example.
    pub(super) insert: &'static str,
    pub(super) kind: CompletionItemKind,
    pub(super) detail: &'static str,
}

/// `#` commands offered inside maths.
pub(super) const TYPST_COMMANDS: &[Entry] = &[
    entry("#let", CompletionItemKind::KEYWORD, "Let binding"),
    entry("#set", CompletionItemKind::KEYWORD, "Set rule"),
    entry("#show", CompletionItemKind::KEYWORD, "Show rule"),
    entry("#import", CompletionItemKind::KEYWORD, "Import"),
    entry("#include", CompletionItemKind::KEYWORD, "Include"),
    entry("#figure", CompletionItemKind::KEYWORD, "Figure"),
    entry("#table", CompletionItemKind::KEYWORD, "Table"),
    entry("#image", CompletionItemKind::KEYWORD, "Image"),
    entry("#link", CompletionItemKind::KEYWORD, "Link"),
    entry("#text", CompletionItemKind::KEYWORD, "Text"),
    entry("#rect", CompletionItemKind::KEYWORD, "Rectangle"),
    entry("#circle", CompletionItemKind::KEYWORD, "Circle"),
    entry("#line", CompletionItemKind::KEYWORD, "Line"),
    entry("#grid", CompletionItemKind::KEYWORD, "Grid"),
    entry("#stack", CompletionItemKind::KEYWORD, "Stack"),
    entry("#box", CompletionItemKind::KEYWORD, "Box"),
    entry("#align", CompletionItemKind::KEYWORD, "Align"),
    entry("#place", CompletionItemKind::KEYWORD, "Place"),
    entry("#quote", CompletionItemKind::KEYWORD, "Quote"),
    entry("#raw", CompletionItemKind::KEYWORD, "Raw text"),
    entry("#context", CompletionItemKind::KEYWORD, "Context"),
    entry("#counter", CompletionItemKind::KEYWORD, "Counter"),
    entry("#state", CompletionItemKind::KEYWORD, "State"),
    entry("#locate", CompletionItemKind::KEYWORD, "Locate"),
    entry("#measure", CompletionItemKind::KEYWORD, "Measure"),
    entry("#layout", CompletionItemKind::KEYWORD, "Layout"),
    entry("#heading", CompletionItemKind::KEYWORD, "Heading"),
    entry("#list", CompletionItemKind::KEYWORD, "List"),
    entry("#enum", CompletionItemKind::KEYWORD, "Enumeration"),
    entry("#terms", CompletionItemKind::KEYWORD, "Terms"),
    entry("#emph", CompletionItemKind::KEYWORD, "Emphasis"),
    entry("#strong", CompletionItemKind::KEYWORD, "Strong"),
    entry("#smallcaps", CompletionItemKind::KEYWORD, "Small caps"),
    entry("#sub", CompletionItemKind::KEYWORD, "Subscript"),
    entry("#super", CompletionItemKind::KEYWORD, "Superscript"),
    entry("#strike", CompletionItemKind::KEYWORD, "Strikethrough"),
    entry("#highlight", CompletionItemKind::KEYWORD, "Highlight"),
];

/// Markdown commands, offered outside maths.
pub(super) const MARKDOWN_ENTRIES: &[Entry] = &[
    markdown_entry("h1", "# ", "Heading 1"),
    markdown_entry("h2", "## ", "Heading 2"),
    markdown_entry("h3", "### ", "Heading 3"),
    markdown_entry("h4", "#### ", "Heading 4"),
    markdown_entry("h5", "##### ", "Heading 5"),
    markdown_entry("h6", "###### ", "Heading 6"),
    markdown_entry("heading", "# ", "Heading"),
    markdown_entry("list", "- ", "Bullet list item"),
    markdown_entry("ulist", "- ", "Bullet list item"),
    markdown_entry("olist", "1. ", "Numbered list item"),
    markdown_entry("numbered", "1. ", "Numbered list item"),
    markdown_entry("task", "- [ ] ", "Task list item"),
    markdown_entry("quote", "> ", "Blockquote"),
    markdown_entry("callout", "> [!NOTE]\n> ", "Note callout"),
    markdown_entry("mathblock", "$$\n\n$$", "Display maths block"),
    markdown_entry("codeblock", "```\n\n```", "Fenced code block"),
    markdown_entry("table", "| | |\n|---|---|\n| | |\n", "Table"),
    markdown_entry("hr", "---\n", "Horizontal rule"),
    markdown_entry("bold", "**bold**", "Bold text"),
    markdown_entry("italic", "*italic*", "Italic text"),
    markdown_entry("underline", "<u>underline</u>", "Underlined text"),
    markdown_entry("strike", "~~strikethrough~~", "Strikethrough"),
    markdown_entry("highlight", "==highlight==", "Highlighted text"),
    markdown_entry("inlinemath", "$ $", "Inline maths"),
    markdown_entry("inlinecode", "` `", "Inline code"),
    markdown_entry("link", "[]()", "Link"),
    markdown_entry("image", "![]()", "Image"),
];

const fn entry(label: &'static str, kind: CompletionItemKind, detail: &'static str) -> Entry {
    Entry {
        label,
        filter: label,
        insert: label,
        kind,
        detail,
    }
}

const fn markdown_entry(label: &'static str, insert: &'static str, detail: &'static str) -> Entry {
    Entry {
        label,
        filter: label,
        insert,
        kind: CompletionItemKind::SNIPPET,
        detail,
    }
}
