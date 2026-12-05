//! Fallback policy that adds the bundled Noto CJK and Hebrew faces to another policy.

use std::sync::Arc;

use bytes::Bytes;
use pdf_font::{
    FallbackCandidate, FallbackProvider, FontError, FontProgramFormat, GlyphFallbackRequest,
    WholeFontFallbackRequest,
};

const NOTO_SANS_CJK_JP_REGULAR: &[u8] = include_bytes!("../assets/NotoSansCJKjp-Regular.otf");
const NOTO_SANS_HEBREW_REGULAR: &[u8] = include_bytes!("../assets/NotoSansHebrew-Regular.otf");

/// Fallback policy that substitutes the Noto CJK face for CJK fonts and appends the Noto CJK and
/// Hebrew faces to another policy's missing-glyph candidates.
pub struct ScriptFallbackProvider {
    /// Policy consulted for fonts outside the predefined CJK collections.
    inner: Arc<dyn FallbackProvider>,
}

impl ScriptFallbackProvider {
    /// Creates a policy that adds the bundled script faces to `inner`.
    #[must_use]
    pub fn new(inner: Arc<dyn FallbackProvider>) -> Self {
        Self { inner }
    }
}

impl FallbackProvider for ScriptFallbackProvider {
    fn whole_font_candidates(
        &self,
        request: &WholeFontFallbackRequest<'_>,
    ) -> Result<Vec<FallbackCandidate>, FontError> {
        if request.pdf_font.is_cjk_spec() {
            return Ok(vec![cjk_candidate()]);
        }
        self.inner.whole_font_candidates(request)
    }

    fn glyph_candidates(
        &self,
        request: &GlyphFallbackRequest<'_>,
    ) -> Result<Vec<FallbackCandidate>, FontError> {
        let Some(pdf_font) = request.pdf_font else {
            return self.inner.glyph_candidates(request);
        };
        let mut candidates = if pdf_font.is_cjk_spec() {
            vec![cjk_candidate()]
        } else {
            // The CJK face also covers Greek, Cyrillic, and symbols, such as card suits, that
            // the Western Latin substitutes lack.
            let mut candidates = self.inner.glyph_candidates(request)?;
            candidates.push(cjk_candidate());
            candidates
        };
        // Neither the Latin substitutes nor the CJK face cover Hebrew.
        if matches!(request.character, '\u{0590}'..='\u{05FF}' | '\u{FB1D}'..='\u{FB4F}') {
            candidates.push(FallbackCandidate::memory(
                Bytes::from_static(NOTO_SANS_HEBREW_REGULAR),
                FontProgramFormat::OpenTypeCff,
            ));
        }
        Ok(candidates)
    }
}

/// Returns the bundled Noto Sans CJK face as a fallback candidate.
fn cjk_candidate() -> FallbackCandidate {
    FallbackCandidate::memory(
        Bytes::from_static(NOTO_SANS_CJK_JP_REGULAR),
        FontProgramFormat::OpenTypeCff,
    )
}
