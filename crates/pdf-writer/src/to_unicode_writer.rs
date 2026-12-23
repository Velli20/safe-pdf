//! `/ToUnicode` maps, which make drawn text searchable and accessible.

use crate::font::GlyphUsage;

/// Writes the CMap from a font's glyph codes to the text they stand for.
pub struct ToUnicodeWriter<'a> {
    /// The glyphs and their text.
    usage: &'a GlyphUsage,
}

impl<'a> ToUnicodeWriter<'a> {
    /// Creates a writer for the glyphs in `usage`.
    #[must_use]
    pub fn new(usage: &'a GlyphUsage) -> Self {
        Self { usage }
    }

    /// Writes the CMap program.
    #[must_use]
    pub fn write(&self) -> Vec<u8> {
        todo!("write bfrange and bfchar sections")
    }
}
