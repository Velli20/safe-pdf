//! Whether a font can draw text that the document does not contain yet.

use pdf_cmap::UnicodeSequence;
use pdf_font::{GlyphGeometry, pdf_font_handle::PdfFontHandle};

use crate::{
    error::TextError,
    pdf_glyph_resolver::GlyphResolver,
    pdf_text_decoder::{DecodedGlyph, decode_pdf_text},
    pdf_text_encoder::PdfTextEncoder,
    system::FontSystem,
};

impl FontSystem {
    /// The character codes that show `text` in `font`, or `None` when the font cannot draw all
    /// of it.
    ///
    /// Embedded fonts are often reduced to the glyphs a document uses while their encoding
    /// still names the others. So each code also has to select a glyph of the font that has an
    /// outline and a width. Fonts that are not embedded are supplied by viewers, which are
    /// expected to have what the encoding names.
    ///
    /// # Errors
    /// Propagates character decoding and glyph resolution failures.
    pub fn encode_drawable(
        &self,
        font: &PdfFontHandle,
        text: &str,
    ) -> Result<Option<Vec<u8>>, TextError> {
        let encoder = PdfTextEncoder::new(font.spec())?;
        let mut resolver = GlyphResolver::new(self, font);
        let mut codes = Vec::with_capacity(text.len());
        for character in text.chars() {
            let Some(code) = encoder.code(character) else {
                return Ok(None);
            };
            let start = codes.len();
            codes.extend(code.bytes());
            let bytes = codes.get(start..).unwrap_or_default();
            let mut is_drawable = false;
            decode_pdf_text(font.spec(), bytes, |decoded| {
                is_drawable = resolver.draws(character, &decoded)?;
                Ok::<(), TextError>(())
            })?;
            if !is_drawable {
                return Ok(None);
            }
        }
        Ok(Some(codes))
    }
}

impl GlyphResolver<'_> {
    /// Whether `decoded` shows `character` with a glyph of the font itself, or of the one that
    /// substitutes a font that is not embedded.
    fn draws(&mut self, character: char, decoded: &DecodedGlyph<'_>) -> Result<bool, TextError> {
        if !matches!(decoded.unicode, UnicodeSequence::Scalar(scalar) if scalar == character) {
            return Ok(false);
        }
        let font = self.font();
        if font.uses_substitute() {
            return Ok(true);
        }
        if !decoded.declared_width {
            return Ok(false);
        }
        let resolved = self.resolve(decoded)?;
        // The glyphs of a Type 3 font are numbered from zero, without one for missing glyphs.
        if !font.spec().is_type3() && !resolved.is_primary_glyph() {
            return Ok(false);
        }
        if character.is_whitespace() {
            return Ok(true);
        }
        let geometry = resolved.face(font).glyph_geometry(resolved.glyph_id)?;
        Ok(match geometry {
            Some(GlyphGeometry::Outline(outline)) => !outline.verbs.is_empty(),
            Some(GlyphGeometry::Type3(_)) => true,
            None => false,
        })
    }
}
