//! Whole-font and missing-glyph fallback from the Standard 14 faces bundled with this crate.

use bytes::Bytes;

use crate::error::FontError;
use crate::fallback::{
    FallbackCandidate, FallbackProvider, GlyphFallbackRequest, WholeFontFallbackRequest,
};
use crate::font::{FontProgramFormat, FontSource};
use crate::pdf_font_spec::PdfFontSpec;
use crate::standard14;

/// Fallback policy that substitutes a PDF font's Standard 14 face.
///
/// Scripts those faces lack, such as CJK and Hebrew, need a provider that adds faces covering
/// them on top of this one.
pub struct Standard14FallbackProvider;

impl FallbackProvider for Standard14FallbackProvider {
    fn whole_font_candidates(
        &self,
        request: &WholeFontFallbackRequest<'_>,
    ) -> Result<Vec<FallbackCandidate>, FontError> {
        Ok(vec![request.pdf_font.standard14_candidate()])
    }

    fn glyph_candidates(
        &self,
        request: &GlyphFallbackRequest<'_>,
    ) -> Result<Vec<FallbackCandidate>, FontError> {
        Ok(request
            .pdf_font
            .map(PdfFontSpec::standard14_candidate)
            .into_iter()
            .collect())
    }
}

impl PdfFontSpec {
    /// Returns the bundled Standard 14 face that substitutes for this whole font.
    fn standard14_candidate(&self) -> FallbackCandidate {
        let font = self.substitute_standard14();
        let program = Bytes::from_static(standard14::fallback_font_bytes(font));
        FallbackCandidate {
            standard: Some(font),
            ..FallbackCandidate::memory(program, FontProgramFormat::Cff)
        }
    }
}

impl FallbackCandidate {
    /// Wraps an in-memory font program, its first face, as a fallback candidate.
    #[must_use]
    pub fn memory(data: Bytes, format: FontProgramFormat) -> Self {
        Self {
            source: FontSource::Memory {
                data,
                format,
                face_index: 0,
            },
            standard: None,
        }
    }
}
