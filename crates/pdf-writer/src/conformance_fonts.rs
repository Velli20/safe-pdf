//! Checks of the glyphs a document draws.

use pdf_font::GlyphId;

use crate::{
    conformance::{Conformance, ConformanceReport, ConformanceViolation},
    font::FontSet,
};

/// The glyph fonts show for characters they do not have.
const MISSING_GLYPH: GlyphId = GlyphId(0);

/// Checks fonts by the glyphs drawn with them.
pub(crate) struct FontRules<'a> {
    /// The fonts of the document.
    pub(crate) fonts: &'a FontSet,
}

impl FontRules<'_> {
    /// Adds what is wrong with the fonts to `report`.
    pub(crate) fn check(&self, report: &mut ConformanceReport) {
        let conformance = report.conformance;
        for (id, font) in self.fonts.iter() {
            for (glyph, text) in &font.usage().glyphs {
                report.require(
                    *glyph != MISSING_GLYPH,
                    ConformanceViolation::MissingGlyph,
                    Some(id),
                );
                let text = text.as_slice();
                let is_mapped = !text.is_empty()
                    && text
                        .iter()
                        .all(|character| conformance.allows_text(*character));
                report.require(
                    is_mapped || conformance == Conformance::PdfA2b,
                    ConformanceViolation::UnmappedGlyph,
                    Some(id),
                );
            }
        }
    }
}

impl Conformance {
    /// Whether a glyph can stand for `character`. Private characters mean nothing to a
    /// screen reader.
    fn allows_text(self, character: char) -> bool {
        match character {
            '\0' | '\u{FEFF}' | '\u{FFFE}' => false,
            '\u{E000}'..='\u{F8FF}' | '\u{F0000}'.. => self != Self::PdfUa2,
            _ => true,
        }
    }
}
