//! Find the maths expressions in a Markdown document.

use std::collections::HashSet;

use gpui_kit::component::text::markdown_ast;

/// One maths expression to compile.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    /// Stable cache key. It includes the inline/display mode.
    pub key: String,
    /// Formula source, with outer whitespace removed.
    pub source: String,
    pub display: bool,
}

/// A stable key that keeps inline and display versions of one formula apart.
pub(crate) fn cache_key(source: &str, display: bool) -> String {
    format!("{}:{source}", if display { 'd' } else { 'i' })
}

/// Every maths expression in `source`, in document order.
pub fn expressions(source: &str) -> Vec<Request> {
    // These are the options gpui-base parses Markdown with, so a `$` that
    // yields a maths node there also yields one here.
    let mut options = markdown::ParseOptions::gfm();
    options.constructs.math_text = true;
    options.constructs.math_flow = true;

    let Ok(tree) = markdown::to_mdast(source, &options) else {
        return Vec::new();
    };

    let mut requests = Vec::new();
    let mut seen = HashSet::new();
    collect_maths(&tree, &mut requests, &mut seen);
    requests
}

/// The source and mode of a maths node, or `None` for any other node.
///
/// The compiler and the preview plugin share this, so they agree on what is
/// maths and on the trimmed source used for the cache key.
pub(crate) fn math_node(node: &markdown_ast::Node) -> Option<(&str, bool)> {
    let (value, display) = match node {
        markdown_ast::Node::Math(math) => (math.value.as_str(), true),
        markdown_ast::Node::InlineMath(math) => (math.value.as_str(), false),
        _ => return None,
    };
    let source = value.trim();
    (!source.is_empty()).then_some((source, display))
}

fn collect_maths(
    node: &markdown_ast::Node,
    requests: &mut Vec<Request>,
    seen: &mut HashSet<String>,
) {
    // Walk the whole tree: maths can sit in headings, lists, quotes and table
    // cells as well as top-level paragraphs.
    if let Some((source, display)) = math_node(node) {
        let key = cache_key(source, display);
        if seen.insert(key.clone()) {
            requests.push(Request {
                key,
                source: source.to_owned(),
                display,
            });
        }
    }

    if let Some(children) = node.children() {
        for child in children {
            collect_maths(child, requests, seen);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn parses_the_preview_fixture() {
        let requests = expressions(include_str!("../../tests/fixtures/preview.md"));

        assert_eq!(requests.len(), 4);
        assert!(
            requests
                .iter()
                .any(|request| !request.display && request.source.contains("a^2 + b^2"))
        );
        assert!(
            requests
                .iter()
                .any(|request| request.display && request.source.contains("sum_(i=1)^n"))
        );
        assert!(
            requests
                .iter()
                .any(|request| request.display && request.source.contains("#let x = 10"))
        );
    }

    #[::core::prelude::v1::test]
    fn finds_inline_and_display_maths() {
        let requests = expressions("Text $x^2$ and\n\n$$\na/b\n$$\n");

        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].source, "x^2");
        assert!(!requests[0].display);
        assert_eq!(requests[1].source, "a/b");
        assert!(requests[1].display);
    }

    #[::core::prelude::v1::test]
    fn ignores_maths_inside_code() {
        let requests = expressions("`$x$`\n\n```\n$y$\n```\n\n$z$");

        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].source, "z");
    }

    #[::core::prelude::v1::test]
    fn finds_definitions_inside_a_display_block() {
        let requests = expressions("$$\n#let x = 10\n#let sol = x + 1\n#sol\n$$");

        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].source, "#let x = 10\n#let sol = x + 1\n#sol");
        assert!(requests[0].display);
    }

    #[::core::prelude::v1::test]
    fn compiles_a_repeated_formula_once() {
        let requests = expressions("$x$ and $x$ again");

        assert_eq!(requests.len(), 1);
    }

    #[::core::prelude::v1::test]
    fn keeps_inline_and_display_versions_apart() {
        let requests = expressions("$x$\n\n$$\nx\n$$");

        assert_eq!(requests.len(), 2);
        assert_ne!(requests[0].key, requests[1].key);
    }
}
