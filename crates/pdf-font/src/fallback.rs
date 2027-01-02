//! Runtime whole-font substitution and missing-glyph fallback contracts.

use crate::error::FontError;
use crate::font::{FontFaceId, FontSource};
use crate::pdf_font_spec::PdfFontSpec;
use crate::standard14::Standard14Font;

/// Request for a complete substitute before PDF text decoding begins.
pub struct WholeFontFallbackRequest<'a> {
    /// Normalized PDF resource whose primary program is unusable.
    pub pdf_font: &'a PdfFontSpec,
    /// Faces already attempted during this resolution operation.
    pub excluded_faces: &'a [FontFaceId],
}

/// Request for candidate faces covering one missing Unicode scalar.
pub struct GlyphFallbackRequest<'a> {
    /// Missing Unicode scalar.
    pub character: char,
    /// Source PDF font when fallback occurs in a PDF run.
    pub pdf_font: Option<&'a PdfFontSpec>,
    /// Faces already attempted for this glyph.
    pub excluded_faces: &'a [FontFaceId],
}

/// Ordered source proposed by a fallback provider.
#[derive(Debug, Clone)]
pub struct FallbackCandidate {
    /// Font program source to attempt.
    pub source: FontSource,
    /// The standard font that `source` is the bundled substitute of, if it is one.
    pub standard: Option<Standard14Font>,
}

/// Application-supplied policy for runtime font substitution.
pub trait FallbackProvider: Send + Sync {
    /// Returns ordered candidates that can replace an unusable primary font.
    fn whole_font_candidates(
        &self,
        request: &WholeFontFallbackRequest<'_>,
    ) -> Result<Vec<FallbackCandidate>, FontError>;

    /// Returns ordered candidates expected to cover one missing scalar.
    fn glyph_candidates(
        &self,
        request: &GlyphFallbackRequest<'_>,
    ) -> Result<Vec<FallbackCandidate>, FontError>;
}
