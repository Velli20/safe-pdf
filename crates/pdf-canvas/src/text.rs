use pdf_cmap::UnicodeSequence;
use pdf_graphics::{quad::Quad, rect::Rect};

/// One selectable glyph span in rendered device coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct TextGlyph {
    /// Unicode scalar values represented by this glyph span.
    pub unicode: UnicodeSequence,
    /// Axis-aligned device-space bounds for hit testing and highlighting.
    pub bounds: Rect,
    /// The device-space area of the glyph, in reading order: along the ascender side from where
    /// the glyph starts to where it ends, then back along the descender side. Turns with the text.
    pub cell: Quad,
}
