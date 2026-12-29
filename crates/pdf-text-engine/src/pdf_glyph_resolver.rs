//! Selection of the face and glyph that draw each decoded PDF character code.
//!
//! A code is drawn from the PDF font's primary face when that face has a glyph for it, and
//! otherwise from a fallback face supplying its Unicode scalar. Decisions are memoized for the
//! lifetime of one resolver, including misses, so repeated codes and scalars resolve once.

use std::collections::HashMap;
use std::sync::Arc;

use pdf_cmap::{Cid, PdfCode, WritingMode};
use pdf_font::glyph_name_to_unicode::glyph_name_to_unicode;
use pdf_font::pdf_font_handle::PdfFontHandle;
use pdf_font::{FontFace, GlyphFallbackRequest, GlyphId};

use crate::error::TextError;
use crate::pdf_text_decoder::{DecodedGlyph, GlyphSelector};
use crate::system::FontSystem;

/// Face ownership chosen for one resolved glyph.
///
/// Primary glyphs use a marker rather than cloning the primary `Arc` for every character. A
/// fallback face must be owned because it is loaded during layout and must outlive the resolver.
#[derive(Clone)]
enum ResolvedFace {
    /// The primary face already owned by the [`PdfFontHandle`].
    Primary,
    /// A dynamically loaded face that supplies a missing Unicode character.
    Fallback(Arc<dyn FontFace>),
}

/// Physical face and glyph ID selected for one decoded PDF code.
#[derive(Clone)]
pub(crate) struct ResolvedGlyph {
    /// Whether the glyph uses the handle's primary face or an owned fallback face.
    face: ResolvedFace,
    /// Face-local glyph identifier.
    pub(crate) glyph_id: GlyphId,
    /// Whether the code stands for a character that no face has.
    pub(crate) is_missing: bool,
}

impl ResolvedGlyph {
    /// The `.notdef` glyph of the primary face, drawn when no face supplies the code.
    const NOTDEF: Self = Self {
        face: ResolvedFace::Primary,
        glyph_id: GlyphId(0),
        is_missing: false,
    };

    /// Borrows the selected face without changing shared ownership counts.
    #[inline]
    pub(crate) fn face<'a>(&'a self, font: &'a PdfFontHandle) -> &'a dyn FontFace {
        self.face_arc(font).as_ref()
    }

    /// Returns the shared face selected for this glyph.
    #[inline]
    pub(crate) fn face_arc<'a>(&'a self, font: &'a PdfFontHandle) -> &'a Arc<dyn FontFace> {
        match &self.face {
            ResolvedFace::Primary => font.primary(),
            ResolvedFace::Fallback(face) => face,
        }
    }

    /// Whether the glyph is drawn from the PDF font program itself: its primary face when that
    /// face is not a whole-font substitute.
    #[inline]
    pub(crate) const fn is_from_font_program(&self, font: &PdfFontHandle) -> bool {
        !font.uses_substitute() && matches!(self.face, ResolvedFace::Primary)
    }

    /// Replaces a glyph drawn from a substitute or fallback face with the face's vertical form
    /// in vertical writing. A font program's own CIDs already select its vertical forms, so
    /// its glyphs are kept.
    fn into_writing_mode(mut self, font: &PdfFontHandle) -> Self {
        if font.spec().writing_mode() == WritingMode::Vertical
            && !self.is_from_font_program(font)
            && let Some(vertical) = self.face(font).vertical_glyph(self.glyph_id)
        {
            self.glyph_id = vertical;
        }
        self
    }

    /// Whether the glyph is drawn from the primary face and is not `.notdef`.
    pub(crate) fn is_primary_glyph(&self) -> bool {
        matches!(self.face, ResolvedFace::Primary) && self.glyph_id != GlyphId(0)
    }
}

/// Resolves decoded codes of one PDF font to the face and glyph drawing them.
pub(crate) struct GlyphResolver<'a> {
    /// Font services used for on-demand fallback loading.
    system: &'a FontSystem,
    /// Loaded PDF font, including its normalized specification and primary face.
    font: &'a PdfFontHandle,
    /// Resolution decisions for PDF source codes already seen.
    by_code: HashMap<PdfCode, ResolvedGlyph>,
    /// Glyph fallback decisions, including definitive misses.
    ///
    /// The Unicode scalar is sufficient as the key because a resolver belongs to exactly one
    /// PDF font. Caching misses prevents repeatedly querying providers for a character they
    /// cannot supply.
    by_character: HashMap<char, ResolvedGlyph>,
}

impl<'a> GlyphResolver<'a> {
    /// Starts a resolver with empty caches.
    pub(crate) fn new(system: &'a FontSystem, font: &'a PdfFontHandle) -> Self {
        Self {
            system,
            font,
            by_code: HashMap::new(),
            by_character: HashMap::new(),
        }
    }

    /// The PDF font this resolver selects glyphs for.
    #[inline]
    pub(crate) const fn font(&self) -> &'a PdfFontHandle {
        self.font
    }

    /// Resolves a decoded selector against the primary face and then the fallback provider.
    ///
    /// Explicit selectors and Unicode lookup are attempted on the primary face first. If no glyph
    /// is found, the first Unicode scalar drives per-glyph fallback; multi-scalar mappings still
    /// describe one PDF glyph and therefore do not request several faces. Missing Unicode or
    /// exhausted fallback resolves to glyph zero (`.notdef`) on the primary face. In vertical
    /// writing a glyph not drawn from the font program takes its face's vertical form.
    #[inline]
    pub(crate) fn resolve(
        &mut self,
        decoded: &DecodedGlyph<'_>,
    ) -> Result<ResolvedGlyph, TextError> {
        if let Some(cached) = self.by_code.get(&decoded.source_code) {
            return Ok(cached.clone());
        }
        let resolved = match self.select_primary(decoded) {
            Some(glyph_id) => ResolvedGlyph {
                face: ResolvedFace::Primary,
                glyph_id,
                is_missing: false,
            },
            None => match decoded.character() {
                Some(character) => self.fallback(character)?,
                None => ResolvedGlyph::NOTDEF,
            },
        }
        .into_writing_mode(self.font);
        self.by_code.insert(decoded.source_code, resolved.clone());
        Ok(resolved)
    }

    /// Loads the first fallback face with a glyph for `character`, or `.notdef` when none has.
    fn fallback(&mut self, character: char) -> Result<ResolvedGlyph, TextError> {
        if let Some(cached) = self.by_character.get(&character) {
            return Ok(cached.clone());
        }
        let excluded = [self.font.primary().id()];
        let candidates = self.system.glyph_candidates(&GlyphFallbackRequest {
            character,
            pdf_font: Some(self.font.spec()),
            excluded_faces: &excluded,
        })?;
        let resolved = candidates
            .into_iter()
            .filter_map(|candidate| self.system.load_fallback_face(candidate).ok())
            .find_map(|face| {
                let glyph_id = face.glyph_for_char(character)?;
                Some(ResolvedGlyph {
                    face: ResolvedFace::Fallback(face),
                    glyph_id,
                    is_missing: false,
                })
            })
            .unwrap_or(ResolvedGlyph {
                is_missing: true,
                ..ResolvedGlyph::NOTDEF
            });
        self.by_character.insert(character, resolved.clone());
        Ok(resolved)
    }

    /// Selects a glyph already available in the primary face without consulting fallback
    /// services.
    ///
    /// Whole-font substitutes prefer Unicode because embedded glyph IDs, names, and CIDs
    /// generally do not address the substitute's glyph space. An encoding glyph name with a
    /// standard Unicode value still says which glyph the code draws, so a substitute covering
    /// that value draws it before consulting the code's `/ToUnicode` mapping, which only
    /// describes extracted text and may disagree. A substitute lacking a mapped character
    /// therefore leaves it to fallback rather than drawing whatever glyph its CID or glyph ID
    /// indexes. Native faces try their explicit PDF selector first, then use the first
    /// Unicode scalar as a recovery path. Without an explicit selector, a one-byte code is looked
    /// up in the face's code-keyed cmap subtables or built-in encoding: before Unicode for a
    /// symbolic font, whose codes address that mapping directly, and after it otherwise. A
    /// symbolic font's encoding name that the face cannot resolve, as in a TrueType subset with
    /// only code-keyed cmaps and no `post` names, falls back to that same code lookup before
    /// Unicode. The PDF font's own built-in encoding answers `.notdef` for codes it leaves
    /// unassigned, so a symbolic font never draws a glyph guessed from the code's Unicode. A
    /// substitute's encoding is unrelated to the PDF's codes, so a code it leaves unassigned is
    /// left to Unicode and fallback instead.
    fn select_primary(&self, decoded: &DecodedGlyph<'_>) -> Option<GlyphId> {
        let face = self.font.primary().as_ref();
        let prefer_unicode = self.font.uses_substitute();
        let symbolic = self.font.spec().is_symbolic();
        let unicode_glyph = || {
            decoded
                .character()
                .and_then(|character| face.glyph_for_char(character))
        };
        let encoded_glyph = || match &decoded.selector {
            GlyphSelector::GlyphName(name) => glyph_name_to_unicode(name.0.as_ref())
                .and_then(|character| face.glyph_for_char(character)),
            _ => None,
        };
        if prefer_unicode && let Some(glyph) = encoded_glyph().or_else(unicode_glyph) {
            return Some(glyph);
        }
        let code_glyph = || {
            decoded
                .single_byte_code()
                .and_then(|code| face.glyph_for_code(code))
                .filter(|glyph| !prefer_unicode || *glyph != GlyphId(0))
        };
        let selected = match &decoded.selector {
            GlyphSelector::GlyphId(_) | GlyphSelector::Cid(_) if prefer_unicode => None,
            GlyphSelector::GlyphId(glyph) => Some(*glyph),
            GlyphSelector::GlyphName(name) => face
                .glyph_for_name(name)
                .or_else(|| (symbolic && !prefer_unicode).then(code_glyph).flatten()),
            GlyphSelector::Cid(Cid(cid)) => Some(GlyphId(*cid)),
            GlyphSelector::Unspecified => {
                return if symbolic {
                    code_glyph().or_else(unicode_glyph)
                } else {
                    unicode_glyph().or_else(code_glyph)
                };
            }
        };
        selected.or_else(unicode_glyph)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use pdf_cmap::{Type0EncodingCMap, UnicodeSequence};
    use pdf_font::{
        CidFontKind, CidFontSpec, CidSystemInfo, CidToGidMap, GlyphWidth, PdfFontDescriptor,
        PdfFontSpec, PdfMetrics, Type0FontSpec, cid_vertical_metrics::CidVerticalMetrics,
        glyph_widths_map::GlyphWidthsMap,
    };
    use pdf_graphics::point::Point;

    fn calibri_type0_spec() -> Arc<PdfFontSpec> {
        Arc::new(PdfFontSpec::Type0(Type0FontSpec {
            base_font: Arc::from(b"Calibri".as_slice()),
            encoding: Arc::new(Type0EncodingCMap::from_name(b"Identity-H").unwrap()),
            descendant: CidFontSpec {
                kind: CidFontKind::Type2,
                descriptor: PdfFontDescriptor::default(),
                program: None,
                system_info: CidSystemInfo::default(),
                metrics: PdfMetrics {
                    default: GlyphWidth::Assumed(1000.0),
                    explicit: GlyphWidthsMap::default(),
                },
                vertical: CidVerticalMetrics::default(),
                cid_to_gid: CidToGidMap::Identity,
                cid_to_unicode: None,
            },
            to_unicode: None,
        }))
    }

    fn decoded_cid(cid: u32, character: Option<char>) -> DecodedGlyph<'static> {
        DecodedGlyph {
            source_code: PdfCode::new(cid, 2).unwrap(),
            selector: GlyphSelector::Cid(Cid(cid)),
            unicode: character.map(UnicodeSequence::from).unwrap_or_default(),
            advance: Point::default(),
            declared_width: false,
            vertical_origin: Point::default(),
        }
    }

    #[test]
    fn substitute_face_does_not_index_raw_cid_when_unicode_is_missing() {
        let system = FontSystem::bundled();
        let handle = system
            .load_pdf_font(calibri_type0_spec())
            .expect("substitute should load");
        assert!(handle.uses_substitute());
        let mut resolver = GlyphResolver::new(&system, &handle);

        // An unmapped CID on a whole-font substitute must resolve to `.notdef`, not `GlyphId(130)`.
        let unmapped = resolver.resolve(&decoded_cid(130, None)).unwrap();
        assert_eq!(unmapped.glyph_id, GlyphId(0));

        // A mapped character resolves through the substitute's Unicode cmap.
        let mapped = resolver.resolve(&decoded_cid(4, Some('A'))).unwrap();
        assert_ne!(mapped.glyph_id, GlyphId(0));
    }

    #[test]
    fn native_face_still_uses_raw_cid_when_unicode_is_missing() {
        let system = FontSystem::bundled();
        let substitute = system
            .load_pdf_font(calibri_type0_spec())
            .expect("substitute should load");
        let native = PdfFontHandle::new(
            Arc::clone(substitute.shared_spec()),
            Arc::clone(substitute.primary()),
            substitute.source().clone(),
        );
        let mut resolver = GlyphResolver::new(&system, &native);

        let resolved = resolver.resolve(&decoded_cid(42, None)).unwrap();
        assert_eq!(resolved.glyph_id, GlyphId(42));
    }
}
