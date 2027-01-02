//! Choice of fonts to draw instead of those of a document.

use std::sync::{Arc, PoisonError};

use bytes::Bytes;
use pdf_font::{
    FallbackCandidate, FontError, FontFace, FontFaceId, FontSource, FontTraits,
    GlyphFallbackRequest, GlyphId, PdfFontSpec, Standard14Font, SubstituteFont,
    WholeFontFallbackRequest, pdf_font_handle::PdfFontHandle,
};

use crate::{
    loaded_font::LoadedFont,
    offered_fonts::{CollectionSupport, OfferedFont},
    system::{FallbackSourceKey, FontSystem},
    wanted_font::WantedFont,
};

/// A font that is drawn instead of a whole font of a document.
pub(crate) struct WholeFontSubstitute {
    /// The font.
    pub(crate) font: Arc<LoadedFont>,
    /// What it is, and how close.
    pub(crate) description: SubstituteFont,
}

/// A glyph for a character that the font of a document lacks.
pub(crate) struct FallbackGlyph {
    /// The face it is from.
    pub(crate) face: Arc<dyn FontFace>,
    /// Its identifier in that face.
    pub(crate) glyph_id: GlyphId,
}

/// A fallback font for some text.
#[derive(Debug, Clone)]
pub struct FallbackFont {
    /// Its file.
    pub source: FontSource,
    /// What it is, and how close to the font that is wanted.
    pub description: SubstituteFont,
}

impl FontSystem {
    /// Offers the face at `face_index` of the TrueType or OpenType font or collection `file` for
    /// text that the fonts of a document cannot draw: characters they lack, and all text in fonts
    /// that are not embedded.
    ///
    /// Of the fonts that are offered, the closest is used. Text stands out as in the font of the
    /// document if possible. Then the family counts, which can be the same or one made to replace
    /// it with the same widths, then how much the widths of characters differ from those that the
    /// document states, and then the width and weight of the font. Fonts made for Chinese, Japanese
    /// or Korean are only compared among themselves. In what order fonts are added makes no
    /// difference, and adding one twice does not either.
    ///
    /// Bundled fonts are used when no offered one is closer. [`PdfFontHandle::substitute`] and
    /// [`Self::substitute_face`] tell which font is used.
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
    ) -> Result<(), FontError> {
        self.offer(file.into(), face_index, false)
    }

    /// Adds a font of the host, or a bundled one.
    pub(crate) fn offer(
        &self,
        file: Bytes,
        face_index: u32,
        is_bundled: bool,
    ) -> Result<(), FontError> {
        let source = FontSource::from_file(file, face_index);
        self.offered.add(LoadedFont {
            face: self.registry.load(source.clone())?,
            traits: FontTraits::of_program(&source),
            source,
            is_bundled,
        });
        Ok(())
    }

    /// The fonts added with [`Self::add_fallback_font`] that are closer to `wanted` than the
    /// standard font for it, from the closest on. Only those that have at least one of the
    /// characters of `text`, not counting spaces, are returned. Widths are compared too if `wanted`
    /// states any.
    #[must_use]
    pub fn closer_fonts_for(&self, wanted: &WantedFont<'_>, text: &str) -> Vec<FallbackFont> {
        let standard = wanted.standard.map(|font| self.standard_substitute(font));
        let Some(Ok(standard)) = standard else {
            return Vec::new();
        };
        let fonts = self.closer_fonts(wanted, &standard);
        wanted.describe_suitable(fonts, text)
    }

    /// All offered fonts for new text like `wanted` that have at least one of the characters of
    /// `text`, not counting spaces, from the closest on. Widths are not compared.
    #[must_use]
    pub fn fallback_fonts_for(&self, wanted: &WantedFont<'_>, text: &str) -> Vec<FallbackFont> {
        let fonts = match wanted.collection {
            Some(collection) => self.offered.for_collection(collection, &wanted.traits),
            None => self.offered.by_closeness(&wanted.traits),
        };
        wanted.describe_suitable(fonts, text)
    }

    /// What the font with the face `face` is as a substitute for `font`, for a face that glyphs of
    /// `font` were drawn with. `None` when that is the font of the document itself.
    #[must_use]
    pub fn substitute_face(
        &self,
        font: &PdfFontHandle,
        face: FontFaceId,
    ) -> Option<SubstituteFont> {
        if font.primary().id() == face {
            return font.substitute().cloned();
        }
        let wanted = font.traits();
        let offered = self.offered.list(|offered| offered.font.face.id() == face);
        if let Some(offered) = offered.first() {
            return Some(offered.font.as_substitute(wanted, None));
        }
        let loaded = self.fallback_faces.read();
        let loaded = loaded.unwrap_or_else(PoisonError::into_inner);
        let found = loaded.values().find(|loaded| loaded.face.id() == face);
        // Programs that are not in memory are not kept.
        Some(found.map_or_else(SubstituteFont::unknown, |found| {
            found.as_substitute(wanted, None)
        }))
    }

    /// The glyph for `character`, which `font` lacks, from the closest font that has it; `None`
    /// when none does. Fonts that are not close come after the standard font.
    pub(crate) fn fallback_glyph(
        &self,
        font: &PdfFontHandle,
        character: char,
    ) -> Result<Option<FallbackGlyph>, FontError> {
        let glyph_of = |found: &LoadedFont| {
            Some(FallbackGlyph {
                glyph_id: found.face.glyph_for_char(character)?,
                face: Arc::clone(&found.face),
            })
        };
        let offered_glyph = |fonts: Vec<Arc<OfferedFont>>| {
            let mut fonts = fonts.iter();
            fonts.find_map(|offered| glyph_of(&offered.font))
        };
        let wanted = WantedFont::looking_like(font);
        let provided = self.fallback.glyph_candidates(&GlyphFallbackRequest {
            character,
            pdf_font: Some(font.spec()),
            excluded_faces: &[font.primary().id()],
        })?;
        let provided = self.load_candidates(provided);
        // Fonts for these languages draw them better than the Latin ones of the provider.
        if let Some(collection) = wanted.collection {
            let offered = offered_glyph(self.offered.for_collection(collection, &wanted.traits));
            return Ok(offered.or_else(|| provided.iter().find_map(|found| glyph_of(found))));
        }
        let closer = match provided.first() {
            Some(standard) if wanted.standard.is_some() => self.closer_fonts(&wanted, standard),
            _ => Vec::new(),
        };
        let close =
            offered_glyph(closer).or_else(|| provided.iter().find_map(|found| glyph_of(found)));
        Ok(close.or_else(|| offered_glyph(self.offered.by_closeness(&wanted.traits))))
    }

    /// The font to draw instead of `spec`, whose program is missing or unusable: the closest one
    /// that is offered, or else the first of the provider that can be loaded.
    ///
    /// # Errors
    /// Fails with [`FontError::FallbackExhausted`] when there is none.
    pub(crate) fn whole_font_substitute(
        &self,
        spec: &PdfFontSpec,
    ) -> Result<WholeFontSubstitute, FontError> {
        let provided = self.provided_for(spec)?;
        let wanted = WantedFont::like(spec);
        let offered = match (wanted.collection, provided.first()) {
            (Some(collection), _) => {
                let mut fonts = self.offered.for_collection(collection, &wanted.traits);
                fonts.retain(|font| font.support_of(collection) != CollectionSupport::Missing);
                fonts
            }
            (None, Some(standard)) if wanted.standard.is_some() => {
                self.closer_fonts(&wanted, standard)
            }
            _ => Vec::new(),
        };
        let offered = offered.first().map(|offered| Arc::clone(&offered.font));
        let font = offered.or_else(|| provided.into_iter().next());
        let font = font.ok_or(FontError::FallbackExhausted)?;
        Ok(WholeFontSubstitute {
            description: wanted.describe(&font),
            font,
        })
    }

    /// The font of the provider that substitutes the standard font `font`.
    ///
    /// # Errors
    /// Fails when there is none.
    pub(crate) fn standard_substitute(
        &self,
        font: Standard14Font,
    ) -> Result<Arc<LoadedFont>, FontError> {
        let provided = self.provided_for(&PdfFontSpec::from(font))?;
        provided
            .into_iter()
            .next()
            .ok_or(FontError::FallbackExhausted)
    }

    /// The offered fonts that are closer to `wanted` than `standard`, from the closest on.
    fn closer_fonts(
        &self,
        wanted: &WantedFont<'_>,
        standard: &LoadedFont,
    ) -> Vec<Arc<OfferedFont>> {
        let fonts = self.offered.with_letters_for(&wanted.traits);
        wanted.closer_than(standard, fonts)
    }

    /// The fonts of the provider that can be loaded to substitute all of `spec`, in its order.
    fn provided_for(&self, spec: &PdfFontSpec) -> Result<Vec<Arc<LoadedFont>>, FontError> {
        let candidates = self
            .fallback
            .whole_font_candidates(&WholeFontFallbackRequest {
                pdf_font: spec,
                excluded_faces: &[],
            })?;
        Ok(self.load_candidates(candidates))
    }

    /// Loads `candidates`, without those that cannot be: later ones may use a different format.
    fn load_candidates(&self, candidates: Vec<FallbackCandidate>) -> Vec<Arc<LoadedFont>> {
        let candidates = candidates.into_iter();
        let loaded = candidates.filter_map(|candidate| self.load_candidate(candidate).ok());
        loaded.collect()
    }

    /// Loads a candidate of the provider, reusing the font loaded earlier for the same program.
    ///
    /// In-memory candidates are cached for the lifetime of the system; other sources load anew.
    /// A loaded face carries no per-request state, so one face serves every request.
    fn load_candidate(&self, candidate: FallbackCandidate) -> Result<Arc<LoadedFont>, FontError> {
        let key = FallbackSourceKey::from_source(&candidate.source);
        // Entries are inserted only after their face has loaded, so a poisoned map is still valid.
        if let Some(key) = &key {
            let loaded = self.fallback_faces.read();
            let loaded = loaded.unwrap_or_else(PoisonError::into_inner);
            if let Some(font) = loaded.get(key) {
                return Ok(Arc::clone(font));
            }
        }
        let source = candidate.source;
        let font = Arc::new(LoadedFont {
            face: self.registry.load(source.clone())?,
            traits: match candidate.standard {
                Some(font) => Some(font.into()),
                None => FontTraits::of_program(&source),
            },
            is_bundled: candidate.standard.is_some(),
            source,
        });
        if let Some(key) = key {
            let loaded = self.fallback_faces.write();
            let mut loaded = loaded.unwrap_or_else(PoisonError::into_inner);
            loaded.insert(key, Arc::clone(&font));
        }
        Ok(font)
    }
}

impl WantedFont<'_> {
    /// Describes those of `fonts` that suit `text`, which should look like this font.
    fn describe_suitable(&self, fonts: Vec<Arc<OfferedFont>>, text: &str) -> Vec<FallbackFont> {
        let shown = text.chars().filter(|character| !character.is_whitespace());
        let has_some = |font: &LoadedFont| {
            let mut shown = shown.clone();
            shown.any(|character| font.face.glyph_for_char(character).is_some())
        };
        let fonts = fonts.iter().map(|offered| &offered.font);
        let suitable = fonts.filter(|font| self.accepts(font) && has_some(font));
        let described = suitable.map(|font| FallbackFont {
            source: font.source.clone(),
            description: font.as_substitute(&self.traits, None),
        });
        described.collect()
    }
}
