//! Extract maths from Markdown, compile each expression with Typst, and
//! draw the SVG.
//!
//! A formula is compiled on its own, so an edit only recompiles the formulas
//! whose source changed. The cache is shared with the Markdown plugins.

mod cache;
mod compiler;
mod extract;
mod plugin;

pub use cache::{MathCache, MathResult};
pub use compiler::Compiler;
pub use extract::{Request, expressions};
pub use plugin::MathPlugin;

use gpui_kit::*;

/// Format an interface colour as the `#rrggbb` Typst accepts.
pub fn hex(colour: Hsla) -> String {
    let rgba = colour.to_rgb();
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}",
        channel(rgba.r),
        channel(rgba.g),
        channel(rgba.b)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn formats_colours_as_hex() {
        assert_eq!(hex(rgb(0x1e1e1e).into()), "#1e1e1e");
    }
}
