//! Render maths nodes from the compiled SVG cache.

use gpui_kit::component::{
    ActiveTheme as _,
    text::{
        InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext, MarkdownPlugin,
        markdown_ast,
    },
};
use gpui_kit::*;

use super::cache::{MathCache, MathResult};
use super::extract::cache_key;

/// Inline formulas are compiled at a reference size and scaled to the text
/// they sit in, so the same SVG works at any font size.
const INLINE_REFERENCE_PX: f32 = 16.0 * 96.0 / 72.0;

/// Typst's maths face has a smaller x-height than the interface font, so a
/// formula set at the same point size looks small. KaTeX corrects by the same
/// factor.
const INLINE_SCALE: f32 = 1.21;

/// Typst's SVG has no baseline and is tight around the ink. This estimate
/// keeps a formula near the text baseline instead of on its descent.
const BASELINE_FRACTION: f32 = 0.9;

/// Draws maths nodes with the cached Typst result: block nodes centred and
/// inline nodes scaled to the text around them.
#[derive(Clone)]
pub struct MathPlugin {
    cache: MathCache,
    display: bool,
}

impl MathPlugin {
    /// A plugin for `$$ ... $$` blocks.
    pub fn block(cache: MathCache) -> Self {
        Self {
            cache,
            display: true,
        }
    }

    /// A plugin for `$ ... $` runs inside a line.
    pub fn inline(cache: MathCache) -> Self {
        Self {
            cache,
            display: false,
        }
    }

    fn node_name(&self) -> &'static str {
        if self.display {
            "carmenta-math-block"
        } else {
            "carmenta-math-inline"
        }
    }

    fn entry(&self, node: &MarkdownNode) -> Option<MathResult> {
        // The parse step stored the cache key on the node, so rendering is a
        // lookup and does not re-parse the formula.
        let key = node.data::<String>()?;
        self.cache.get(key)
    }

    fn fallback_block(&self, node: &MarkdownNode, cx: &App) -> AnyElement {
        let theme = cx.theme();
        div()
            .w_full()
            .flex()
            .justify_center()
            .py_2()
            .font_family(theme.mono_font_family.clone())
            .text_size(theme.mono_font_size)
            .text_color(theme.muted_foreground)
            .child(node.as_text().to_owned())
            .into_any_element()
    }
}

impl MarkdownPlugin for MathPlugin {
    fn is_block(&self) -> bool {
        self.display
    }

    fn name(&self) -> &str {
        self.node_name()
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        _cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let (value, display) = match node {
            markdown_ast::Node::Math(math) => (math.value.as_str(), true),
            markdown_ast::Node::InlineMath(math) => (math.value.as_str(), false),
            _ => return None,
        };

        if display != self.display {
            return None;
        }

        let source = value.trim();
        if source.is_empty() {
            return None;
        }

        // Only the key and source are kept. Compilation happens outside the
        // parser, on the background executor.
        Some(
            MarkdownNode::new(self.node_name(), cache_key(source, display))
                .text(source.to_owned())
                .accessibility_label(source.to_owned()),
        )
    }

    fn render(&self, node: &MarkdownNode, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        // A miss is normal while Typst is still working; show the source so a
        // display block keeps roughly its place instead of disappearing.
        match self.entry(node) {
            Some(Ok(math)) => div()
                .w_full()
                .flex()
                .justify_center()
                .py_2()
                .child(
                    img(math.image.clone())
                        .w(px(math.width))
                        .h(px(math.height))
                        .max_w_full()
                        .object_fit(ObjectFit::Contain),
                )
                .into_any_element(),
            _ => self.fallback_block(node, cx),
        }
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        if self.display {
            return None;
        }

        // Inline formulas are compiled at a fixed size and scaled to the text
        // around them, so the same SVG works at any UI font size.
        let scale = context.font_size() / px(INLINE_REFERENCE_PX) * INLINE_SCALE;
        let (element, baseline) = match self.entry(node) {
            Some(Ok(math)) => {
                let height = math.height * scale;
                (
                    img(math.image.clone())
                        .w(px(math.width * scale))
                        .h(px(height))
                        .into_any_element(),
                    px(height * BASELINE_FRACTION),
                )
            }
            _ => {
                let theme = cx.theme();
                (
                    div()
                        .font_family(theme.mono_font_family.clone())
                        .text_size(context.font_size())
                        .text_color(theme.muted_foreground)
                        .child(node.as_text().to_owned())
                        .into_any_element(),
                    context.font_size() * 0.8,
                )
            }
        };

        Some(InlineElement::new(element).with_baseline(baseline))
    }
}
