//! Placement of one resolved glyph: its advance, its glyph-to-layout transform and its cell.

use pdf_cmap::WritingMode;
use pdf_font::pdf_font_handle::PdfFontHandle;
use pdf_font::{
    FontError, FontFace, FontFaceId, LineMetrics, PDF_GLYPH_SPACE_UNITS_PER_EM, PdfFontSpec,
};
use pdf_graphics::{point::Point, rect::Rect, transform::Transform};

use crate::pdf_glyph_resolver::ResolvedGlyph;
use crate::pdf_text_decoder::DecodedGlyph;
use crate::text_parameters::TextParameters;

/// Global metrics of the face a glyph is drawn from, as placement uses them.
///
/// A face omitting metrics is placed with [`PDF_GLYPH_SPACE_UNITS_PER_EM`] and
/// [`LineMetrics::FALLBACK`].
#[derive(Clone, Copy)]
pub(crate) struct FaceMetrics {
    /// The face the metrics were read from.
    pub(crate) face_id: FontFaceId,
    /// Design units per em, the scale denominator of the face's glyph coordinates.
    units_per_em: f32,
    /// Ascender and descender in fractions of the font size.
    line: LineMetrics,
}

impl FaceMetrics {
    /// Reads the metrics of `face`.
    pub(crate) fn of(face: &dyn FontFace) -> Self {
        let metrics = face.metrics();
        Self {
            face_id: face.id(),
            units_per_em: metrics.map_or(PDF_GLYPH_SPACE_UNITS_PER_EM, |value| {
                f32::from(value.units_per_em.get())
            }),
            line: metrics
                .and_then(|metrics| metrics.line)
                .unwrap_or(LineMetrics::FALLBACK),
        }
    }

    /// The distance `units`, in design units of the face, in fractions of the font size.
    pub(crate) fn in_em(&self, units: f32) -> f32 {
        units / self.units_per_em
    }

    /// Builds the glyph-to-layout transform at `origin`.
    ///
    /// Type 3 glyphs begin in the PDF-provided font matrix. Other faces begin with a
    /// units-per-em normalization, narrowed horizontally by `width_scale` for fitted fallback
    /// glyphs. Font size, horizontal scaling, pen position, and text rise are then composed in
    /// layout coordinates.
    #[inline]
    pub(crate) fn glyph_transform(
        &self,
        spec: &PdfFontSpec,
        parameters: &TextParameters,
        origin: Point,
        width_scale: f32,
    ) -> Transform {
        let mut transform = match spec {
            PdfFontSpec::Type3(font) => font.font_matrix,
            _ => Transform::from_scale(width_scale / self.units_per_em, 1.0 / self.units_per_em),
        };
        transform.scale(
            parameters.font_size * parameters.horizontal_scale,
            parameters.font_size,
        );
        transform.translate(origin.x, origin.y + parameters.rise);
        transform
    }

    /// Computes a conservative layout-space cell for one positioned glyph.
    ///
    /// `origin` is the glyph's own origin. Horizontal cells span the PDF advance; vertical cells
    /// span one em, since the glyph is drawn upright between the pen positions. Both use the face
    /// ascender and descender for their vertical extent.
    #[inline]
    pub(crate) fn glyph_bounds(
        &self,
        parameters: &TextParameters,
        origin: Point,
        advance: Point,
        writing_mode: WritingMode,
    ) -> Rect {
        let baseline = origin.y + parameters.rise;
        let width = match writing_mode {
            WritingMode::Horizontal => advance.x,
            WritingMode::Vertical => parameters.font_size * parameters.horizontal_scale,
        };
        Rect {
            left: origin.x,
            top: baseline + self.line.descent * parameters.font_size,
            right: origin.x + width,
            bottom: baseline + self.line.ascent * parameters.font_size,
        }
        .normalized()
    }
}

/// Advance and horizontal glyph scale chosen for one glyph.
pub(crate) struct GlyphFit {
    /// Advance per unit of font size, before text-state spacing and scaling.
    pub(crate) natural: Point,
    /// Horizontal compression applied to the glyph outline.
    pub(crate) width_scale: f32,
}

impl GlyphFit {
    /// Fits `resolved` as drawn from `face`, whose metrics are `metrics`.
    ///
    /// PDF widths remain authoritative for glyphs of the PDF font program and in vertical
    /// writing. Horizontal glyphs supplied by a substitute or fallback face advance by the
    /// PDF width when the font declares one, and are compressed to it when the face glyph
    /// is wider. Without a declared width they use the face's own advance, falling back to the
    /// PDF default when the face lacks the glyph.
    ///
    /// # Errors
    /// Propagates a failure to evaluate the face glyph's advance.
    #[inline]
    pub(crate) fn new(
        font: &PdfFontHandle,
        resolved: &ResolvedGlyph,
        face: &dyn FontFace,
        metrics: &FaceMetrics,
        decoded: &DecodedGlyph<'_>,
    ) -> Result<Self, FontError> {
        if resolved.is_from_font_program(font)
            || font.spec().writing_mode() == WritingMode::Vertical
        {
            return Ok(Self::unscaled(decoded.advance));
        }
        Ok(match face.horizontal_advance(resolved.glyph_id)? {
            Some(advance) => Self::foreign(
                advance / metrics.units_per_em,
                decoded.advance,
                decoded.declared_width,
            ),
            None => Self::unscaled(decoded.advance),
        })
    }

    /// Keeps `natural` and draws the glyph at its own width.
    #[inline]
    const fn unscaled(natural: Point) -> Self {
        Self {
            natural,
            width_scale: 1.0,
        }
    }

    /// Chooses the advance and horizontal glyph scale for a glyph drawn from a foreign face.
    ///
    /// `face_width` is the face glyph's advance in em units. When `fit_to_pdf_width` is set,
    /// the glyph advances by the PDF width and a glyph wider than it is compressed horizontally,
    /// so the substitute occupies exactly the space the PDF font reserved. Otherwise the face's
    /// own advance is kept so its outline retains its intended spacing.
    fn foreign(face_width: f32, pdf_natural: Point, fit_to_pdf_width: bool) -> Self {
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
