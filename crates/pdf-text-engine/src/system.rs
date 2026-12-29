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

use bytes::Bytes;

use crate::error::TextError;
use crate::missing_characters::MissingCharacters;
use crate::pdf_text_encoder::PdfTextEncoder;
use crate::script_font::ScriptFonts;
use crate::text::{PdfTextItem, PdfTextRun, PositionedGlyph};
use crate::text_parameters::TextParameters;
use pdf_font::fallback::WholeFontFallbackRequest;
use pdf_font::pdf_font_handle::PdfFontHandle;
use pdf_font::{
    FallbackCandidate, FallbackProvider, FontFace, FontProgramFormat, FontRegistry, FontSource,
    GlyphFallbackRequest, PdfFontSpec, SimpleFontSpec, Standard14FallbackProvider, Standard14Font,
    Type3FontSpec, cff::CffFontDriver, true_type::TrueTypeFontDriver, type0::Type0FontDriver,
    type1::Type1FontDriver, type3::Type3FontDriver,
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
    /// Fonts for scripts that `fallback` does not cover.
    script_fonts: ScriptFonts,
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
            script_fonts: ScriptFonts::default(),
            fallback_faces: RwLock::new(HashMap::new()),
        }
    }

    /// Builds a font system with every bundled font driver and the bundled fallback policy.
    ///
    /// The policy substitutes Standard 14 faces. With the `script-fallback` feature the Noto CJK
    /// and Hebrew faces are there as if they were added with [`Self::add_fallback_font`].
    #[must_use]
    pub fn bundled() -> Arc<Self> {
        let mut registry = FontRegistry::new();
        registry.register(Arc::new(Type1FontDriver::new()));
        registry.register(Arc::new(CffFontDriver::new()));
        registry.register(Arc::new(Type0FontDriver::new()));
        registry.register(Arc::new(TrueTypeFontDriver::new()));
        registry.register(Arc::new(Type3FontDriver::new()));
        let system = Self::new(registry, Arc::new(Standard14FallbackProvider));
        #[cfg(feature = "script-fallback")]
        for file in [
            pdf_font_script_fallback::NOTO_SANS_HEBREW,
            pdf_font_script_fallback::NOTO_SANS_CJK,
        ] {
            // Without them the system still works, as it does without the feature.
            let _ = system.add_fallback_font(Bytes::from_static(file), 0);
        }
        Arc::new(system)
    }

    /// Adds the face at `face_index` of the TrueType or OpenType font or collection `file`, for
    /// characters that the other fonts lack. If it is made for Chinese, Japanese or Korean, it
    /// also stands in for such fonts that a document does not embed. The font added last is
    /// tried first, but one that only has the characters of a language comes after those made for
    /// it. A font that was added before is not kept twice.
    ///
    /// Text drawn or read from now on uses it. Fonts loaded before keep the face that stands in
    /// for them, and recordings of pages keep their glyphs.
    ///
    /// # Errors
    /// Fails without changing anything when the file cannot be loaded, as with WOFF files.
    pub fn add_fallback_font(
        &self,
        file: impl Into<Bytes>,
        face_index: u32,
    ) -> Result<(), pdf_font::FontError> {
        let source = FontSource::from_file(file.into(), face_index);
        if self.script_fonts.promote(&source) {
            return Ok(());
        }
        let face = self.load_fallback_face(FallbackCandidate {
            source: source.clone(),
        })?;
        self.script_fonts.add(source, face.as_ref());
        Ok(())
    }

    /// The characters of `text` that can neither be typed in a standard font nor be drawn with
    /// one of the fallback fonts that `can_use` accepts, such as those that may be embedded.
    ///
    /// # Errors
    /// Fails when the standard font cannot be loaded.
    pub fn missing_characters(
        &self,
        text: &str,
        can_use: impl Fn(&FontSource) -> bool,
    ) -> Result<MissingCharacters, TextError> {
        let spec = SimpleFontSpec::win_ansi(Standard14Font::Helvetica);
        let standard = PdfTextEncoder::new(&PdfFontSpec::Simple(spec))?;
        let faces: Vec<_> = self
            .script_fonts
            .all()
            .into_iter()
            .filter(|candidate| can_use(&candidate.source))
            .filter_map(|candidate| self.load_fallback_face(candidate).ok())
            .collect();
        let mut missing = MissingCharacters::default();
        missing.extend(text.chars().filter(|character| {
            standard.code(*character).is_none()
                && !faces
                    .iter()
                    .any(|face| face.glyph_for_char(*character).is_some())
        }));
        Ok(missing)
    }

    /// The fallback fonts that have at least one of the characters of `text`, not counting
    /// spaces, in the order they are tried.
    #[must_use]
    pub fn fallback_fonts_for(&self, text: &str) -> Vec<FontSource> {
        let shown = text.chars().filter(|character| !character.is_whitespace());
        let candidates = self.script_fonts.all().into_iter();
        candidates
            .filter(|candidate| {
                let face = self.load_fallback_face(candidate.clone());
                face.is_ok_and(|face| shown.clone().any(|c| face.glyph_for_char(c).is_some()))
            })
            .map(|candidate| candidate.source)
            .collect()
    }

    /// The faces to try for a character that the primary face of a font lacks, in order.
    pub(crate) fn glyph_candidates(
        &self,
        request: &GlyphFallbackRequest<'_>,
    ) -> Result<Vec<FallbackCandidate>, pdf_font::FontError> {
        let mut candidates = self.fallback.glyph_candidates(request)?;
        let script = self.script_fonts.all();
        let is_cjk = request
            .pdf_font
            .is_some_and(|font| font.cjk_collection().is_some());
        // Fonts for these languages draw them better than the Latin ones of the provider.
        let position = if is_cjk { 0 } else { candidates.len() };
        candidates.splice(position..position, script);
        Ok(candidates)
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

    /// Returns the first loadable whole-font fallback candidate, with the source it was loaded
    /// from. Script fonts for the CJK collection of the font come before those of the provider.
    ///
    /// A candidate-specific load error does not stop the search because later candidates may use a
    /// different format or driver. If the provider supplies no loadable face, the error is
    /// normalized to [`FontError::FallbackExhausted`].
    fn load_whole_font_fallback(
        &self,
        spec: &PdfFontSpec,
    ) -> Result<(Arc<dyn FontFace>, FontSource), pdf_font::FontError> {
        let script = spec
            .cjk_collection()
            .map(|collection| self.script_fonts.for_collection(collection));
        let provided = self
            .fallback
            .whole_font_candidates(&WholeFontFallbackRequest {
                pdf_font: spec,
                excluded_faces: &[],
            })?;
        for candidate in script.into_iter().flatten().chain(provided) {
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
