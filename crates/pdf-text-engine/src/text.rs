//! PDF text inputs and backend-independent positioned glyph output.

use pdf_cmap::PdfCode;
use pdf_font::GlyphId;
use pdf_font::pdf_font_handle::PdfFontHandle;
use pdf_graphics::{point::Point, rect::Rect, transform::Transform};

use crate::text_parameters::TextParameters;
pub use pdf_content_stream_operators::PdfTextItem;

/// Borrowed PDF text input retaining the selected font resource and positioning operands.
pub struct PdfTextRun<'a> {
    /// Loaded PDF font resource.
    pub font: &'a PdfFontHandle,
    /// Text and positioning operands in source order.
    pub items: &'a [PdfTextItem],
    /// Current PDF text-state values.
    pub parameters: TextParameters,
}

/// One glyph with an absolute layout position.
#[derive(Clone)]
pub struct PositionedGlyph {
    /// Face-specific glyph identifier.
    pub glyph_id: GlyphId,
    /// Transform from the face's glyph coordinates into layout coordinates.
    pub local_transform: Transform,
    /// Glyph bounds in layout coordinates.
    pub bounds: Rect,
    /// The character code that shows the glyph.
    pub code: PdfCode,
    /// The pen position before the glyph, in layout coordinates.
    pub pen: Point,
    /// The pen movement past the glyph, in layout coordinates.
    pub advance: Point,
    /// Unicode scalars represented by this glyph.
    pub unicode: pdf_cmap::UnicodeSequence,
    /// Whether no font has a glyph for the character it represents.
    pub is_missing: bool,
}
