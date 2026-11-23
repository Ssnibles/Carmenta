//! The bundled Typst compiler.
//!
//! The font book is built once and reused for every formula. Each formula is a
//! fresh Typst document, so a formula can use `#let` and `#set` in its own
//! block without leaking into the next one.

use std::{
    borrow::Cow,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use typst::{
    diag::{FileError, FileResult},
    foundations::Bytes,
    syntax::{FileId, Source},
};
use typst_as_lib::{
    TypstEngine, TypstTemplateMainFile, file_resolver::FileResolver,
    typst_kit_options::TypstKitFontOptions,
};
use typst_layout::PagedDocument;
use typst_svg::{SvgOptions, svg};

use gpui_kit::*;

use super::cache::{MathResult, RenderedMath};
use super::extract::Request;

const FALLBACK_COLOUR: &str = "#d4d4d4";
// Reference point sizes. Inline formulas are scaled at render time; display
// formulas use their natural size.
const INLINE_SIZE_PT: f32 = 16.0;
const DISPLAY_SIZE_PT: f32 = 20.0;
const INLINE_MARGIN_PT: f32 = 0.0;
// A little margin stops tall display glyphs clipping at the SVG edge.
const DISPLAY_MARGIN_PT: f32 = 4.0;
const FALLBACK_SIZE: (f32, f32) = (160.0, 40.0);

/// An in-process Typst compiler. The font book is built once and reused for
/// every formula, so no Typst process is spawned per expression.
pub struct Compiler {
    engine: TypstEngine<TypstTemplateMainFile>,
    source: Arc<Mutex<String>>,
}

impl Compiler {
    pub fn new() -> Self {
        let source = Arc::new(Mutex::new(String::new()));
        let engine = TypstEngine::builder()
            .add_file_resolver(DynamicSource(source.clone()))
            .search_fonts_with(TypstKitFontOptions::default())
            .main_file(("main.typ", ""))
            .build();

        Self { engine, source }
    }

    /// Compile the requests in order. The engine is reused, so the cost is
    /// Typst evaluation and layout, not font discovery or process startup.
    pub fn compile_all(&mut self, requests: &[Request], colour: &str) -> Vec<(String, MathResult)> {
        requests
            .iter()
            .map(|request| (request.key.clone(), self.compile(request, colour)))
            .collect()
    }

    fn compile(&mut self, request: &Request, colour: &str) -> MathResult {
        let document = self.document(request, colour);
        *self.source.lock().expect("source lock poisoned") = document;

        let warned = self.engine.compile::<PagedDocument>();
        let document = warned.output.map_err(|error| error.to_string())?;
        let page = document
            .pages()
            .first()
            .ok_or_else(|| "typst produced no pages".to_owned())?;

        let svg = svg(page, &SvgOptions::default());
        if svg.trim().is_empty() {
            return Err("typst produced no output".to_owned());
        }

        let (width, height) = svg_size(&svg).unwrap_or(FALLBACK_SIZE);

        Ok(Arc::new(RenderedMath {
            image: Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes())),
            width,
            height,
        }))
    }

    /// Wrap the formula in the smallest Typst document that produces a usable
    /// SVG: auto-sized page, no background, fixed text size and colour.
    fn document(&self, request: &Request, colour: &str) -> String {
        let (size, margin) = if request.display {
            (DISPLAY_SIZE_PT, DISPLAY_MARGIN_PT)
        } else {
            (INLINE_SIZE_PT, INLINE_MARGIN_PT)
        };

        // Spaces around the body switch Typst into display mode; without them
        // it stays inline, so `sum` keeps its limits beside the operator.
        let formula = if request.display {
            format!("$ {} $", request.source)
        } else {
            format!("${}$", request.source)
        };

        format!(
            "#set page(width: auto, height: auto, margin: {margin}pt, fill: none)\n\
             #set text(size: {size}pt, fill: rgb(\"{}\"))\n\
             {formula}\n",
            sanitise_colour(colour)
        )
    }
}

impl Default for Compiler {
    fn default() -> Self {
        Self::new()
    }
}

/// Resolves the fixed `main.typ` file ID from the compiler's current document.
struct DynamicSource(Arc<Mutex<String>>);

impl FileResolver for DynamicSource {
    fn resolve_binary(&self, id: FileId) -> FileResult<Cow<'_, Bytes>> {
        Err(FileError::NotFound(PathBuf::from(format!("{id:?}"))))
    }

    fn resolve_source(&self, id: FileId) -> FileResult<Cow<'_, Source>> {
        let source = self.0.lock().expect("source lock poisoned").clone();
        Ok(Cow::Owned(Source::new(id, source)))
    }
}

/// Accept only `#rrggbb`; anything else falls back to the default.
fn sanitise_colour(colour: &str) -> &str {
    let is_hex = colour.len() == 7
        && colour.starts_with('#')
        && colour[1..].chars().all(|c| c.is_ascii_hexdigit());

    if is_hex { colour } else { FALLBACK_COLOUR }
}

/// Read the `width`/`height` attributes Typst writes, in logical pixels.
fn svg_size(svg: &str) -> Option<(f32, f32)> {
    Some((dimension(svg, "width")?, dimension(svg, "height")?))
}

fn dimension(svg: &str, name: &str) -> Option<f32> {
    let needle = format!("{name}=\"");
    let start = svg.find(&needle)? + needle.len();
    let end = start + svg[start..].find('"')?;
    let value = &svg[start..end];

    if let Some(value) = value.strip_suffix("pt") {
        value.parse::<f32>().ok().map(|v| v * 96.0 / 72.0)
    } else {
        value
            .strip_suffix("px")
            .unwrap_or(value)
            .parse::<f32>()
            .ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn compiles_a_formula_in_process() {
        let mut compiler = Compiler::new();
        let request = Request {
            key: "i:x".to_owned(),
            source: "x".to_owned(),
            display: false,
        };

        let results = compiler.compile_all(&[request], "#d4d4d4");
        let (key, result) = results.into_iter().next().expect("one result");
        let math = result.expect("formula compiles");

        assert_eq!(key, "i:x");
        assert!(math.width > 0.);
        assert!(math.height > 0.);
    }

    #[::core::prelude::v1::test]
    fn accepts_only_six_digit_hex_colours() {
        assert_eq!(sanitise_colour("#e6edf3"), "#e6edf3");
        assert_eq!(sanitise_colour("#ABCDEF"), "#ABCDEF");
        assert_eq!(sanitise_colour("#fff"), FALLBACK_COLOUR);
        assert_eq!(sanitise_colour("e6edf3"), FALLBACK_COLOUR);
        assert_eq!(sanitise_colour("#e6edfg"), FALLBACK_COLOUR);
    }

    #[::core::prelude::v1::test]
    fn reads_typst_dimensions_in_pixels() {
        let svg = r#"<svg width="45.5pt" height="20pt" viewBox="0 0 45.5 20"></svg>"#;
        let (width, height) = svg_size(svg).expect("dimensions");
        assert!((width - 60.666).abs() < 0.01);
        assert!((height - 26.666).abs() < 0.01);
    }
}
