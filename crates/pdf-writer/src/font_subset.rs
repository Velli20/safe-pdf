//! Reduction of font programs to the glyphs a document uses.

use pdf_font::{FontProgramFormat, FontSource};

use crate::{error::WriteResult, font::GlyphUsage};

/// A font program holding only some of its glyphs.
///
/// Glyph indices are kept, so codes already written into content streams stay valid.
#[derive(Debug, Clone)]
pub struct FontSubset {
    /// The program bytes.
    pub data: Vec<u8>,
    /// The program format, which decides how it is embedded.
    pub format: FontProgramFormat,
    /// The six-letter tag that prefixes the font's name.
    pub tag: [u8; 6],
}

impl FontSubset {
    /// Reduces `source` to the glyphs in `usage`, the glyphs those are composed of, and
    /// `.notdef`.
    ///
    /// # Errors
    /// Fails when the program is malformed.
    pub fn new(source: &FontSource, usage: &GlyphUsage) -> WriteResult<Self> {
        todo!("subset glyf or CFF outlines and drop layout tables")
    }
}
