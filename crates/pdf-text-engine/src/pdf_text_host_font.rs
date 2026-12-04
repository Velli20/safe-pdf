//! The host font program of a PDF font: the program its glyphs are drawn from, with each
//! character mapped onto the glyph layout selects for the code drawn text encodes it as.

use std::sync::Arc;

use pdf_cmap::PdfCode;
use pdf_font::{
    PDF_GLYPH_SPACE_UNITS_PER_EM, PdfFontSpec,
    host_font_program::{HostFontProgram, HostGlyph},
};

use crate::{
    error::TextError,
    pdf_glyph_placement::{FaceMetrics, GlyphFit},
    pdf_glyph_resolver::GlyphResolver,
    pdf_text_decoder::decode_pdf_text,
    pdf_text_encoder::PdfTextEncoder,
    system::FontSystem,
};

impl FontSystem {
    /// The host program named `family` that shows each character `spec` encodes with the
    /// glyph the page draws for its code, advancing by the code's PDF width.
    ///
    /// Characters take the codes of [`PdfTextEncoder`], so a host editing text in this
    /// program shows the glyphs drawn text shows, and lines take the font's line metrics,
    /// so its lines are spaced as drawn lines are. A `comb_cell` width, in thousandths of
    /// an em, spaces the glyphs one per cell. Returns `None` for Type 0 and Type 3
    /// fonts and for a program the host program cannot be built from.
    ///
    /// # Errors
    /// Propagates font loading, character decoding and table writing failures.
    pub fn host_font_program(
        &self,
        spec: Arc<PdfFontSpec>,
        family: &str,
        comb_cell: Option<f32>,
    ) -> Result<Option<HostFontProgram>, TextError> {
        if matches!(spec.as_ref(), PdfFontSpec::Type0(_) | PdfFontSpec::Type3(_)) {
            return Ok(None);
        }
        let encoder = PdfTextEncoder::new(&spec)?;
        let handle = self.load_pdf_font(spec)?;
        let mut resolver = GlyphResolver::new(self, &handle);
        let glyphs: Vec<HostGlyph> = encoder
            .codes()
            .filter_map(|(character, code)| resolver.drawn_glyph(character, code))
            .collect();
        Ok(HostFontProgram::new(
            handle.source(),
            family,
            &glyphs,
            handle.line_metrics(),
            comb_cell,
        )?)
    }
}

impl GlyphResolver<'_> {
    /// The glyph of the primary face that layout draws the one-byte `code` with, mapped from
    /// `character`, with the code's advance in thousandths of an em; `None` when layout draws
    /// it from another face or with the missing glyph.
    fn drawn_glyph(&mut self, character: char, code: PdfCode) -> Option<HostGlyph> {
        let byte = u8::try_from(code.value()).ok()?;
        let mut drawn = None;
        decode_pdf_text(self.font().spec(), &[byte], |decoded| {
            let resolved = self.resolve(&decoded)?;
            if !resolved.is_primary_glyph() {
                return Ok(());
            }
            let font = self.font();
            let face = resolved.face(font);
            let fit = GlyphFit::new(font, &resolved, face, &FaceMetrics::of(face), &decoded)?;
            drawn = Some(HostGlyph {
                character,
                glyph: resolved.glyph_id,
                advance: fit.natural.x * PDF_GLYPH_SPACE_UNITS_PER_EM,
            });
            Ok::<(), TextError>(())
        })
        .ok()?;
        drawn
    }
}
