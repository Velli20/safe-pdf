//! Configured PDF font loading and text layout façade.
//!
//! Runtime fallback is mandatory because a PDF may omit a Standard 14 program or embed malformed
//! font data. Construction therefore takes the registry and fallback provider together:
//!
//! ```no_run
//! use std::sync::Arc;
//!
//! use pdf_font::FontError;
//! use pdf_font::{
//!     FallbackCandidate, FallbackProvider, GlyphFallbackRequest, WholeFontFallbackRequest,
//! };
//! use pdf_font::FontRegistry;
//! use pdf_text_engine::system::FontSystem;
//!
//! struct EmptyFallback;
//!
//! impl FallbackProvider for EmptyFallback {
//!     fn whole_font_candidates(
//!         &self,
//!         _request: &WholeFontFallbackRequest<'_>,
//!     ) -> Result<Vec<FallbackCandidate>, FontError> {
//!         Ok(Vec::new())
//!     }
//!
//!     fn glyph_candidates(
//!         &self,
//!         _request: &GlyphFallbackRequest<'_>,
//!     ) -> Result<Vec<FallbackCandidate>, FontError> {
//!         Ok(Vec::new())
//!     }
//! }
//!
//! let registry = FontRegistry::new();
//! let _system = FontSystem::new(registry, Arc::new(EmptyFallback));
//! ```

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use crate::error::TextError;
use crate::text::{PdfTextItem, PdfTextRun, PositionedGlyph};
use crate::text_parameters::TextParameters;
use pdf_font::fallback::WholeFontFallbackRequest;
use pdf_font::pdf_font_handle::PdfFontHandle;
use pdf_font::{
    FallbackCandidate, FallbackProvider, FontFace, FontProgramFormat, FontRegistry, FontSource,
    PdfFontSpec, Standard14FallbackProvider, Type3FontSpec, cff::CffFontDriver,
    true_type::TrueTypeFontDriver, type0::Type0FontDriver, type1::Type1FontDriver,
    type3::Type3FontDriver,
};
use pdf_graphics::point::Point;

/// Identity of an in-memory fallback program: its buffer address and length, format, and face.
///
/// Keying by address avoids hashing large bundled programs. Each cache entry retains its source,
/// so the buffer stays alive and its address cannot be reused by another program.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct FallbackSourceKey {
    address: usize,
    length: usize,
    format: FontProgramFormat,
    face_index: u32,
}

impl FallbackSourceKey {
    /// Returns the key of an in-memory source, or `None` for sources that are not cached.
    fn from_source(source: &FontSource) -> Option<Self> {
        let FontSource::Memory {
            data,
            format,
            face_index,
        } = source
        else {
            return None;
        };
        Some(Self {
            address: data.as_ptr().addr(),
            length: data.len(),
            format: *format,
            face_index: *face_index,
        })
    }
}

/// A loaded glyph-fallback face with the source that keeps its buffer alive.
struct FallbackFace {
    /// The in-memory program the face was loaded from; retained so its address stays unique.
    _source: FontSource,
    /// The face loaded from `_source`.
    face: Arc<dyn FontFace>,
}

/// Thread-safe façade for loading PDF fonts and producing positioned glyph layouts.
pub struct FontSystem {
    /// Ordered set of drivers used to turn owned font sources into faces.
    registry: FontRegistry,
    /// Application policy for whole-font and per-glyph substitution.
    fallback: Arc<dyn FallbackProvider>,
    /// Glyph-fallback faces, loaded once so runs and pages share faces and their glyph caches.
    fallback_faces: RwLock<HashMap<FallbackSourceKey, FallbackFace>>,
}

impl FontSystem {
    /// Creates a font system with its mandatory loading and fallback services.
    ///
    /// Both services are retained for the lifetime of the system. Sharing the fallback provider
    /// allows callers to reuse an immutable policy without another wrapper type.
    #[must_use]
    pub fn new(registry: FontRegistry, fallback: Arc<dyn FallbackProvider>) -> Self {
        Self {
            registry,
            fallback,
            fallback_faces: RwLock::new(HashMap::new()),
        }
    }

    /// Builds a font system with every bundled font driver and the bundled fallback policy.
    ///
    /// The policy substitutes Standard 14 faces. With the `script-fallback` feature it also
    /// substitutes the Noto CJK face for CJK fonts and tries the Noto CJK and Hebrew faces for
    /// glyphs the other faces lack.
    #[must_use]
    pub fn bundled() -> Arc<Self> {
        let mut registry = FontRegistry::new();
        registry.register(Arc::new(Type1FontDriver::new()));
        registry.register(Arc::new(CffFontDriver::new()));
        registry.register(Arc::new(Type0FontDriver::new()));
        registry.register(Arc::new(TrueTypeFontDriver::new()));
        registry.register(Arc::new(Type3FontDriver::new()));
        let fallback: Arc<dyn FallbackProvider> = Arc::new(Standard14FallbackProvider);
        #[cfg(feature = "script-fallback")]
        let fallback = Arc::new(pdf_font_script_fallback::ScriptFallbackProvider::new(
            fallback,
        ));
        Arc::new(Self::new(registry, fallback))
    }

    /// Returns the configured fallback policy.
    pub(crate) fn fallback_provider(&self) -> &dyn FallbackProvider {
        self.fallback.as_ref()
    }

    /// Loads a normalized PDF font, applying whole-font substitution if necessary.
    ///
    /// Embedded and application-provided programs are tried first. Type 3 specifications are
    /// exposed to the registry as a shared character-procedure map, avoiding a clone of the map.
    /// A missing source or any primary load failure triggers candidates from the configured
    /// fallback policy. The returned handle records whether its primary face is a substitute so
    /// later glyph selection can prefer Unicode over incompatible PDF glyph identifiers.
    #[allow(clippy::arc_with_non_send_sync)]
    pub fn load_pdf_font(
        &self,
        spec: Arc<PdfFontSpec>,
    ) -> Result<PdfFontHandle, pdf_font::FontError> {
        let source = match spec.as_ref() {
            PdfFontSpec::Type3(font) => Some(type3_source(font)),
            other => other.source().cloned(),
        };
        let primary = source.map(|source| {
            self.registry
                .load(source.clone())
                .map(|face| (face, source))
        });

        match primary.transpose() {
            Ok(Some((face, source))) => Ok(PdfFontHandle::new(spec, face, source)),
            Ok(None) | Err(_) => {
                let (face, source) = self.load_whole_font_fallback(spec.as_ref())?;
                Ok(PdfFontHandle::new_with_substitute(spec, face, source))
            }
        }
    }

    /// The horizontal advance of the character codes `text` drawn in `font` at `font_size`;
    /// zero when the codes cannot be laid out.
    #[must_use]
    pub fn text_width(&self, font: &PdfFontHandle, text: &[u8], font_size: f32) -> f32 {
        let items = [PdfTextItem::Text(text.into())];
        let run = PdfTextRun {
            font,
            items: &items,
            parameters: TextParameters {
                font_size,
                ..TextParameters::default()
            },
        };
        self.visit_pdf(&run, |_, _| Ok::<(), TextError>(()))
            .map(|advance| advance.x)
            .unwrap_or_default()
    }

    /// Decodes and positions a PDF text run while emitting each glyph immediately.
    ///
    /// The returned vector is the total text-space advance for the run.
    pub fn visit_pdf<E>(
        &self,
        run: &PdfTextRun<'_>,
        visitor: impl FnMut(&Arc<dyn FontFace>, PositionedGlyph) -> Result<(), E>,
    ) -> Result<Point, E>
    where
        E: From<TextError>,
    {
        crate::pdf_text_layout::visit_pdf(self, run, visitor)
    }

    /// Loads a glyph-fallback candidate, reusing the face loaded earlier for the same program.
    ///
    /// In-memory candidates are cached for the lifetime of the system; other sources load anew.
    /// A loaded face carries no per-request state, so one face serves every request.
    pub(crate) fn load_fallback_face(
        &self,
        candidate: FallbackCandidate,
    ) -> Result<Arc<dyn FontFace>, pdf_font::FontError> {
        let Some(key) = FallbackSourceKey::from_source(&candidate.source) else {
            return self.registry.load(candidate.source);
        };
        // Entries are inserted only after their face has loaded, so a poisoned map is still valid.
        let cached = match self.fallback_faces.read() {
            Ok(faces) => faces.get(&key).map(|entry| Arc::clone(&entry.face)),
            Err(poisoned) => poisoned
                .into_inner()
                .get(&key)
                .map(|entry| Arc::clone(&entry.face)),
        };
        if let Some(face) = cached {
            return Ok(face);
        }
        let face = self.registry.load(candidate.source.clone())?;
        let entry = FallbackFace {
            _source: candidate.source,
            face: Arc::clone(&face),
        };
        match self.fallback_faces.write() {
            Ok(mut faces) => faces.insert(key, entry),
            Err(poisoned) => poisoned.into_inner().insert(key, entry),
        };
        Ok(face)
    }

    /// Returns the first loadable whole-font fallback candidate in provider order, with the
    /// source it was loaded from.
    ///
    /// A candidate-specific load error does not stop the search because later candidates may use a
    /// different format or driver. If the provider supplies no loadable face, the error is
    /// normalized to [`FontError::FallbackExhausted`].
    fn load_whole_font_fallback(
        &self,
        spec: &PdfFontSpec,
    ) -> Result<(Arc<dyn FontFace>, FontSource), pdf_font::FontError> {
        let candidates = self
            .fallback
            .whole_font_candidates(&WholeFontFallbackRequest {
                pdf_font: spec,
                excluded_faces: &[],
            })?;
        for candidate in candidates {
            if let Ok(face) = self.registry.load(candidate.source.clone()) {
                return Ok((face, candidate.source));
            }
        }
        Err(pdf_font::FontError::FallbackExhausted)
    }
}

/// Creates a synthetic Type 3 source by sharing the specification's normalized name map.
///
/// Widths, bounds, and the font matrix remain in [`Type3FontSpec`]; the source contains only stable
/// glyph handles needed by the Type 3 driver and renderer.
fn type3_source(font: &Type3FontSpec) -> FontSource {
    FontSource::Type3 {
        glyphs: Arc::clone(&font.char_procedures.handles),
    }
}
