//! Single-pass PDF glyph fallback, positioning, and run construction.
//!
//! Decoded glyphs are resolved and appended directly to their final face-homogeneous runs. This
//! avoids a pipeline of cloned intermediate records while keeping PDF positioning, global font
//! metrics, and fallback policy as distinct steps.

use std::collections::HashMap;
use std::sync::Arc;

use pdf_graphics::{geometry::Translate, point::Point, rect::Rect, transform::Transform};

use crate::error::TextError;
use crate::pdf_text_decoder::{DecodedGlyph, GlyphSelector, decode_pdf_text};
use crate::system::FontSystem;
use crate::text::{GlyphRun, PdfTextItem, PdfTextRun, PositionedGlyph, TextLayout};
use crate::text_style::TextStyle;
use pdf_cmap::{Cid, PdfCode, WritingMode};
use pdf_font::pdf_font_handle::PdfFontHandle;
use pdf_font::{
    FontFace, FontFaceId, FontMetrics, GlyphFallbackRequest, GlyphId, LineMetrics,
    PDF_GLYPH_SPACE_UNITS_PER_EM, PdfFontSpec,
};

/// Per-layout memoization of glyph fallback results, including definitive misses.
///
/// The Unicode scalar is sufficient as the key because a cache belongs to exactly one layout and
/// therefore one requested PDF font. Caching `None` prevents repeatedly querying providers for a
/// character they cannot supply.
type FallbackCache = HashMap<char, Option<(Arc<dyn FontFace>, GlyphId)>>;

/// Resolves and positions one PDF text run while retaining only final render data.
///
/// Text strings and `TJ` adjustments are consumed in their original order. Each decoded code is
/// immediately resolved to a face, transformed, bounded, and appended to a run; no decoded-glyph
/// collection survives between those stages.
pub(crate) fn layout_pdf(
    system: &FontSystem,
    run: &PdfTextRun<'_>,
) -> Result<TextLayout, TextError> {
    let mut runs: Vec<GlyphRun> = Vec::new();
    let advance = visit_pdf(system, run, |face, glyph| {
        if let Some(glyph_run) = runs
            .last_mut()
            .filter(|glyph_run| glyph_run.face.id() == face.id())
        {
            glyph_run.glyphs.push(glyph);
        } else {
            runs.push(GlyphRun {
                face: Arc::clone(face),
                glyphs: vec![glyph],
            });
        }
        Ok::<(), TextError>(())
    })?;
    Ok(TextLayout { runs, advance })
}

/// Resolves and positions a PDF text run while emitting each glyph immediately.
pub(crate) fn visit_pdf<E>(
    system: &FontSystem,
    run: &PdfTextRun<'_>,
    visitor: impl FnMut(&Arc<dyn FontFace>, PositionedGlyph) -> Result<(), E>,
) -> Result<Point, E>
where
    E: From<TextError>,
{
    let mut layouter = PdfTextLayouter::new(system, run.font, &run.style, visitor);
    for item in run.items {
        match item {
            PdfTextItem::Adjustment(amount) => layouter.adjust(*amount),
            PdfTextItem::Text(bytes) => {
                decode_pdf_text(run.font.spec(), bytes, |decoded| layouter.push(decoded))?;
            }
        }
    }
    Ok(layouter.finish())
}

/// Mutable state for the single pass over a [`PdfTextRun`].
struct PdfTextLayouter<'a, V> {
    /// Font services used for on-demand fallback loading.
    system: &'a FontSystem,
    /// Loaded PDF font, including its normalized specification and primary face.
    font: &'a PdfFontHandle,
    /// PDF text state applied to every item in this input run.
    style: &'a TextStyle,
    /// Direction controlling advances and `TJ` adjustments.
    writing_mode: WritingMode,
    /// Current baseline position relative to the layout origin.
    pen: Point,
    /// Consumer receiving each final positioned glyph.
    visitor: V,
    /// Metrics cached for the most recently resolved face.
    ///
    /// Glyphs normally remain on one face for long stretches, so a single-entry cache avoids a
    /// virtual metrics call without retaining a second face map.
    current_metrics: Option<(FontFaceId, Option<FontMetrics>)>,
    /// Glyph fallback decisions scoped to this layout operation.
    fallback_cache: FallbackCache,
    /// Resolution decisions for repeated PDF source codes in this text operation.
    resolved_cache: HashMap<PdfCode, ResolvedGlyph>,
}

impl<'a, V, E> PdfTextLayouter<'a, V>
where
    V: FnMut(&Arc<dyn FontFace>, PositionedGlyph) -> Result<(), E>,
    E: From<TextError>,
{
    /// Starts a layout at the origin using the font's normalized writing mode.
    fn new(
        system: &'a FontSystem,
        font: &'a PdfFontHandle,
        style: &'a TextStyle,
        visitor: V,
    ) -> Self {
        Self {
            system,
            font,
            style,
            writing_mode: font.spec().writing_mode(),
            pen: Point::default(),
            visitor,
            current_metrics: None,
            fallback_cache: HashMap::new(),
            resolved_cache: HashMap::new(),
        }
    }

    /// Applies one numeric `TJ` adjustment to the current pen.
    ///
    /// PDF adjustments have the opposite sign from pen movement and are expressed in thousandths
    /// of text space. Horizontal scaling affects horizontal writing only.
    fn adjust(&mut self, amount: f32) {
        let adjustment = -amount / PDF_GLYPH_SPACE_UNITS_PER_EM * self.style.font_size;
        match self.writing_mode {
            WritingMode::Horizontal => {
                self.pen.x += adjustment * self.style.horizontal_scale;
            }
            WritingMode::Vertical => self.pen.y += adjustment,
        }
    }

    /// Resolves, positions, and appends one decoded glyph, then advances the pen.
    ///
    /// PDF widths remain authoritative for native faces. Horizontal glyphs supplied by a
    /// substitute or fallback face advance by the explicit PDF width when the font lists one,
    /// and are compressed to it when the face glyph is wider. Without an explicit width they use
    /// the face's own advance, falling back to the PDF default when the face lacks the glyph.
    fn push(&mut self, decoded: DecodedGlyph<'_>) -> Result<(), E> {
        let resolved = if let Some(cached) = self.resolved_cache.get(&decoded.source_code) {
            cached.clone()
        } else {
            let resolved =
                resolve_glyph(self.system, self.font, &mut self.fallback_cache, &decoded)
                    .map_err(E::from)?;
            self.resolved_cache
                .insert(decoded.source_code, resolved.clone());
            resolved
        };
        let face = resolved.face(self.font);
        let face_id = face.id();
        let face_metrics = match self.current_metrics {
            Some((cached_id, metrics)) if cached_id == face_id => metrics,
            _ => {
                let metrics = face.metrics();
                self.current_metrics = Some((face_id, metrics));
                metrics
            }
        };

        let needs_fallback_advance =
            resolved.uses_fallback_face(self.font) && self.writing_mode == WritingMode::Horizontal;
        let pdf_natural = natural_pdf_advance(self.font.spec(), decoded.pdf_advance);
        let fit = if needs_fallback_advance {
            match face.horizontal_advance(resolved.glyph_id) {
                Ok(Some(advance)) => FallbackFit::new(
                    advance / units_per_em(face_metrics),
                    pdf_natural,
                    decoded.explicit_width,
                ),
                Ok(None) | Err(pdf_font::FontError::MissingGlyph { .. }) => {
                    FallbackFit::unscaled(pdf_natural)
                }
                Err(error) => return Err(E::from(TextError::from(error))),
            }
        } else {
            FallbackFit::unscaled(pdf_natural)
        };
        let advance = styled_advance(&decoded, fit.natural, self.style, self.writing_mode);
        let origin = self.glyph_origin(&decoded);
        let transform = glyph_transform(
            self.font.spec(),
            face_metrics,
            self.style,
            origin,
            fit.width_scale,
        );
        let bounds = glyph_bounds(face_metrics, self.style, origin, advance, self.writing_mode);
        let glyph = PositionedGlyph {
            glyph_id: resolved.glyph_id,
            local_transform: transform,
            bounds,
            unicode: decoded.unicode,
        };

        (self.visitor)(resolved.face_arc(self.font), glyph)?;
        self.pen.translate(advance);
        Ok(())
    }

    /// Returns where the glyph's own origin lies relative to the layout origin.
    ///
    /// A vertically written glyph is placed so its vertical origin, the position vector away from
    /// its horizontal origin, falls on the pen; a horizontal glyph sits on the pen.
    fn glyph_origin(&self, decoded: &DecodedGlyph<'_>) -> Point {
        match self.writing_mode {
            WritingMode::Horizontal => self.pen,
            WritingMode::Vertical => {
                let offset = natural_pdf_advance(self.font.spec(), decoded.vertical_origin);
                Point::new(
                    self.pen.x - offset.x * self.style.font_size * self.style.horizontal_scale,
                    self.pen.y - offset.y * self.style.font_size,
                )
            }
        }
    }

    /// Converts the accumulated state into the backend-independent layout result.
    fn finish(self) -> Point {
        self.pen
    }
}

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
struct ResolvedGlyph {
    /// Whether the glyph uses the handle's primary face or an owned fallback face.
    face: ResolvedFace,
    /// Face-local glyph identifier.
    glyph_id: GlyphId,
}

impl ResolvedGlyph {
    /// Borrows the selected face without changing shared ownership counts.
    fn face<'a>(&'a self, font: &'a PdfFontHandle) -> &'a dyn FontFace {
        match &self.face {
            ResolvedFace::Primary => font.primary().as_ref(),
            ResolvedFace::Fallback(face) => face.as_ref(),
        }
    }

    /// Returns the shared face selected for this glyph.
    fn face_arc<'a>(&'a self, font: &'a PdfFontHandle) -> &'a Arc<dyn FontFace> {
        match &self.face {
            ResolvedFace::Primary => font.primary(),
            ResolvedFace::Fallback(face) => face,
        }
    }

    /// Returns whether this glyph comes from a face unrelated to the PDF font program.
    const fn uses_fallback_face(&self, font: &PdfFontHandle) -> bool {
        font.uses_substitute() || matches!(self.face, ResolvedFace::Fallback(_))
    }
}

/// Resolves a decoded selector against the primary face and then the fallback provider.
///
/// Explicit selectors and Unicode lookup are attempted on the primary face first. If no glyph is
/// found, the first Unicode scalar drives per-glyph fallback; multi-scalar mappings still describe
/// one PDF glyph and therefore do not request several faces. Missing Unicode or exhausted fallback
/// resolves to glyph zero (`.notdef`) on the primary face.
fn resolve_glyph(
    system: &FontSystem,
    font: &PdfFontHandle,
    cache: &mut FallbackCache,
    decoded: &DecodedGlyph<'_>,
) -> Result<ResolvedGlyph, TextError> {
    if let Some(glyph_id) = select_glyph(
        font.primary().as_ref(),
        decoded,
        font.uses_substitute(),
        font.spec().is_symbolic(),
    ) {
        return Ok(ResolvedGlyph {
            face: ResolvedFace::Primary,
            glyph_id,
        });
    }

    let Some(character) = decoded.unicode.as_slice().first().copied() else {
        return Ok(ResolvedGlyph {
            face: ResolvedFace::Primary,
            glyph_id: GlyphId(0),
        });
    };
    if let Some(cached) = cache.get(&character) {
        return Ok(match cached {
            Some((face, glyph_id)) => ResolvedGlyph {
                face: ResolvedFace::Fallback(Arc::clone(face)),
                glyph_id: *glyph_id,
            },
            None => ResolvedGlyph {
                face: ResolvedFace::Primary,
                glyph_id: GlyphId(0),
            },
        });
    }

    let excluded = [font.primary().id()];
    let candidates = system
        .fallback_provider()
        .glyph_candidates(&GlyphFallbackRequest {
            character,
            pdf_font: Some(font.spec()),
            excluded_faces: &excluded,
        })?;
    for candidate in candidates {
        let Ok(face) = system.load_fallback_face(candidate) else {
            continue;
        };
        if let Some(glyph_id) = face.glyph_for_char(character) {
            cache.insert(character, Some((Arc::clone(&face), glyph_id)));
            return Ok(ResolvedGlyph {
                face: ResolvedFace::Fallback(face),
                glyph_id,
            });
        }
    }
    cache.insert(character, None);
    Ok(ResolvedGlyph {
        face: ResolvedFace::Primary,
        glyph_id: GlyphId(0),
    })
}

/// Advance and horizontal glyph scale chosen for one glyph.
struct FallbackFit {
    /// Advance per unit of font size, before text-state spacing and scaling.
    natural: Point,
    /// Horizontal compression applied to the glyph outline.
    width_scale: f32,
}

impl FallbackFit {
    /// Keeps `natural` and draws the glyph at its own width.
    const fn unscaled(natural: Point) -> Self {
        Self {
            natural,
            width_scale: 1.0,
        }
    }

    /// Chooses the advance and horizontal glyph scale for a glyph drawn from a fallback face.
    ///
    /// `face_width` is the fallback glyph's advance in em units. When `fit_to_pdf_width` is set,
    /// the glyph advances by the PDF width and a glyph wider than it is compressed horizontally,
    /// so the substitute occupies exactly the space the PDF font reserved. Otherwise the face's
    /// own advance is kept so its outline retains its intended spacing.
    fn new(face_width: f32, pdf_natural: Point, fit_to_pdf_width: bool) -> Self {
        if !fit_to_pdf_width {
            return Self::unscaled(Point::new(face_width, 0.0));
        }
        let width_scale = if pdf_natural.x > 0.0 && face_width > pdf_natural.x {
            pdf_natural.x / face_width
        } else {
            1.0
        };
        Self {
            natural: pdf_natural,
            width_scale,
        }
    }
}

/// Selects a glyph already available in `face` without consulting fallback services.
///
/// Whole-font substitutes prefer Unicode because embedded glyph IDs, names, and CIDs generally do
/// not address the substitute's glyph space. A substitute lacking a mapped character therefore
/// leaves it to fallback rather than drawing whatever glyph its CID or glyph ID indexes. Native
/// faces try their explicit PDF selector first, then use the first Unicode scalar as a recovery
/// path. Without an explicit selector, a one-byte code is looked up in the face's code-keyed cmap
/// subtables or built-in encoding: before Unicode for a symbolic font, whose codes address that
/// mapping directly, and after it otherwise. A symbolic font's encoding name that the face cannot
/// resolve, as in a TrueType subset with only code-keyed cmaps and no `post` names, falls back to
/// that same code lookup before Unicode. The PDF font's own built-in encoding answers
/// `.notdef` for codes it leaves unassigned, so a symbolic font never draws a glyph guessed from
/// the code's Unicode. A substitute's encoding is unrelated to the PDF's codes, so a code it
/// leaves unassigned is left to Unicode and fallback instead.
fn select_glyph(
    face: &dyn FontFace,
    decoded: &DecodedGlyph<'_>,
    prefer_unicode: bool,
    symbolic: bool,
) -> Option<GlyphId> {
    let unicode_glyph = || {
        decoded
            .unicode
            .as_slice()
            .first()
            .and_then(|character| face.glyph_for_char(*character))
    };
    if prefer_unicode && let Some(glyph) = unicode_glyph() {
        return Some(glyph);
    }
    let code_glyph = || {
        (decoded.source_code.byte_len() == 1)
            .then(|| u8::try_from(decoded.source_code.value()).ok())
            .flatten()
            .and_then(|code| face.glyph_for_code(code))
            .filter(|glyph| !prefer_unicode || *glyph != GlyphId(0))
    };
    let selected = match &decoded.selector {
        GlyphSelector::GlyphId(_) | GlyphSelector::Cid(_)
            if prefer_unicode && !decoded.unicode.as_slice().is_empty() =>
        {
            None
        }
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

/// Returns a safe scale denominator for physical font metrics.
///
/// [`PDF_GLYPH_SPACE_UNITS_PER_EM`] is used when a face omits metrics.
fn units_per_em(metrics: Option<FontMetrics>) -> f32 {
    metrics.map_or(PDF_GLYPH_SPACE_UNITS_PER_EM, |value| {
        f32::from(value.units_per_em.get())
    })
}

/// Applies PDF font size, spacing, writing direction, and horizontal scale to an advance.
///
/// Word spacing applies only to the single-byte source code `0x20`, as required by PDF text-state
/// semantics; it is not inferred from the Unicode mapping.
fn styled_advance(
    decoded: &DecodedGlyph<'_>,
    natural: Point,
    style: &TextStyle,
    writing_mode: WritingMode,
) -> Point {
    let word_spacing = if decoded.source_code.byte_len() == 1 && decoded.source_code.value() == 0x20
    {
        style.word_spacing
    } else {
        0.0
    };
    match writing_mode {
        WritingMode::Horizontal => Point::new(
            (natural.x * style.font_size + style.character_spacing + word_spacing)
                * style.horizontal_scale,
            natural.y * style.font_size,
        ),
        WritingMode::Vertical => Point::new(
            natural.x * style.font_size,
            natural.y * style.font_size + style.character_spacing + word_spacing,
        ),
    }
}

/// Converts a PDF width into an advance per unit of font size.
///
/// Type 3 widths are in glyph space and map through the PDF-provided font matrix. Other fonts
/// express widths in thousandths of text space.
fn natural_pdf_advance(spec: &PdfFontSpec, advance: Point) -> Point {
    match spec {
        PdfFontSpec::Type3(font) => font.font_matrix.linear().map_point(advance),
        _ => Point::new(
            advance.x / PDF_GLYPH_SPACE_UNITS_PER_EM,
            advance.y / PDF_GLYPH_SPACE_UNITS_PER_EM,
        ),
    }
}

/// Builds the glyph-to-layout transform at `origin`.
///
/// Type 3 glyphs begin in the PDF-provided font matrix. Other faces begin with a units-per-em
/// normalization, narrowed horizontally by `width_scale` for fitted fallback glyphs. Font size, horizontal scaling, pen position, and text rise are then composed in
/// layout coordinates.
fn glyph_transform(
    spec: &PdfFontSpec,
    metrics: Option<FontMetrics>,
    style: &TextStyle,
    origin: Point,
    width_scale: f32,
) -> Transform {
    let mut transform = match spec {
        PdfFontSpec::Type3(font) => font.font_matrix,
        _ => {
            let units = units_per_em(metrics);
            Transform::from_scale(width_scale / units, 1.0 / units)
        }
    };
    transform.scale(style.font_size * style.horizontal_scale, style.font_size);
    transform.translate(origin.x, origin.y + style.rise);
    transform
}

/// Computes a conservative layout-space cell for one positioned glyph.
///
/// `origin` is the glyph's own origin. Horizontal cells span the PDF advance; vertical cells span
/// one em, since the glyph is drawn upright between the pen positions. Both use the face ascender
/// and descender for their vertical extent, with conventional proportions when the physical face
/// has no global metrics.
fn glyph_bounds(
    face_metrics: Option<FontMetrics>,
    style: &TextStyle,
    origin: Point,
    advance: Point,
    writing_mode: WritingMode,
) -> Rect {
    let line = face_metrics
        .and_then(|metrics| metrics.line)
        .unwrap_or(LineMetrics::FALLBACK);
    let (ascender, descender) = (
        line.ascent * style.font_size,
        line.descent * style.font_size,
    );
    let baseline = origin.y + style.rise;
    match writing_mode {
        WritingMode::Horizontal => Rect {
            left: origin.x,
            top: baseline + descender,
            right: origin.x + advance.x,
            bottom: baseline + ascender,
        }
        .normalized(),
        WritingMode::Vertical => Rect {
            left: origin.x,
            top: baseline + descender,
            right: origin.x + style.font_size * style.horizontal_scale,
            bottom: baseline + ascender,
        }
        .normalized(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pdf_cmap::UnicodeSequence;

    #[test]
    fn word_spacing_applies_only_to_single_byte_space_code() {
        let style = TextStyle {
            font_size: 1.0,
            word_spacing: 2.0,
            ..TextStyle::default()
        };
        let advance = |byte_len| {
            let decoded = DecodedGlyph {
                source_code: PdfCode::new(0x20, byte_len).unwrap(),
                selector: GlyphSelector::Unspecified,
                unicode: UnicodeSequence::default(),
                pdf_advance: Point::default(),
                explicit_width: false,
                vertical_origin: Point::default(),
            };
            styled_advance(
                &decoded,
                Point::new(0.5, 0.0),
                &style,
                WritingMode::Horizontal,
            )
            .x
        };
        assert_eq!(advance(1), 2.5);
        assert_eq!(advance(2), 0.5);
    }
}
