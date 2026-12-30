//! Single-pass PDF text positioning.
//!
//! Text strings and `TJ` adjustments are consumed in their original order. Each decoded code is
//! immediately resolved to a face, placed, and handed to the caller's visitor; no decoded-glyph
//! collection survives between those stages.

use std::sync::Arc;

use pdf_cmap::WritingMode;
use pdf_font::FontFace;
use pdf_graphics::{geometry::Translate, point::Point};

use crate::error::TextError;
use crate::pdf_glyph_placement::{FaceMetrics, GlyphFit};
use crate::pdf_glyph_resolver::GlyphResolver;
use crate::pdf_text_decoder::{DecodedGlyph, decode_pdf_text};
use crate::system::FontSystem;
use crate::text::{PdfTextItem, PdfTextRun, PositionedGlyph};
use crate::text_parameters::TextParameters;

/// Resolves and positions a PDF text run while emitting each glyph immediately, returning the
/// total pen advance.
pub(crate) fn visit_pdf<E>(
    system: &FontSystem,
    run: &PdfTextRun<'_>,
    visitor: impl FnMut(&Arc<dyn FontFace>, PositionedGlyph) -> Result<(), E>,
) -> Result<Point, E>
where
    E: From<TextError>,
{
    let mut layouter = PdfTextLayouter {
        resolver: GlyphResolver::new(system, run.font),
        parameters: &run.parameters,
        writing_mode: run.font.spec().writing_mode(),
        pen: Point::default(),
        metrics: None,
        visitor,
    };
    for item in run.items {
        match item {
            PdfTextItem::Adjustment(amount) => layouter.adjust(*amount),
            PdfTextItem::Text(bytes) => {
                decode_pdf_text(run.font.spec(), bytes, |decoded| layouter.push(decoded))?;
            }
        }
    }
    Ok(layouter.pen)
}

/// Mutable state for the single pass over a [`PdfTextRun`].
struct PdfTextLayouter<'a, V> {
    /// Face and glyph selection for the run's font.
    resolver: GlyphResolver<'a>,
    /// PDF text state applied to every item in this input run.
    parameters: &'a TextParameters,
    /// Direction controlling advances and `TJ` adjustments.
    writing_mode: WritingMode,
    /// Current baseline position relative to the layout origin.
    pen: Point,
    /// Metrics of the most recently resolved face.
    ///
    /// Glyphs normally remain on one face for long stretches, so a single-entry cache avoids a
    /// virtual metrics call without retaining a second face map.
    metrics: Option<FaceMetrics>,
    /// Consumer receiving each final positioned glyph.
    visitor: V,
}

impl<V, E> PdfTextLayouter<'_, V>
where
    V: FnMut(&Arc<dyn FontFace>, PositionedGlyph) -> Result<(), E>,
    E: From<TextError>,
{
    /// Applies one numeric `TJ` adjustment to the current pen.
    fn adjust(&mut self, amount: f32) {
        self.pen
            .translate(self.parameters.adjustment(amount, self.writing_mode));
    }

    /// Resolves, positions, and emits one decoded glyph, then advances the pen.
    fn push(&mut self, decoded: DecodedGlyph<'_>) -> Result<(), E> {
        let resolved = self.resolver.resolve(&decoded)?;
        let font = self.resolver.font();
        let face = resolved.face(font);
        let metrics = self.face_metrics(face);
        let fit =
            GlyphFit::new(font, &resolved, face, &metrics, &decoded).map_err(TextError::from)?;
        let advance =
            self.parameters
                .advance(fit.natural, decoded.is_word_space(), self.writing_mode);
        let origin = self.glyph_origin(&decoded);
        let glyph = PositionedGlyph {
            glyph_id: resolved.glyph_id,
            local_transform: metrics.glyph_transform(
                font.spec(),
                self.parameters,
                origin,
                fit.width_scale,
            ),
            bounds: metrics.glyph_bounds(self.parameters, origin, advance, self.writing_mode),
            code: decoded.source_code,
            pen: self.pen,
            advance,
            unicode: decoded.unicode,
            is_missing: resolved.is_missing,
        };
        (self.visitor)(resolved.face_arc(font), glyph)?;
        self.pen.translate(advance);
        Ok(())
    }

    /// The metrics of `face`, read again only when the face changes.
    fn face_metrics(&mut self, face: &dyn FontFace) -> FaceMetrics {
        match self.metrics {
            Some(metrics) if metrics.face_id == face.id() => metrics,
            _ => *self.metrics.insert(FaceMetrics::of(face)),
        }
    }

    /// Returns where the glyph's own origin lies relative to the layout origin.
    ///
    /// A vertically written glyph is placed so its vertical origin, the position vector away from
    /// its horizontal origin, falls on the pen; a horizontal glyph sits on the pen.
    fn glyph_origin(&self, decoded: &DecodedGlyph<'_>) -> Point {
        match self.writing_mode {
            WritingMode::Horizontal => self.pen,
            WritingMode::Vertical => Point::new(
                self.pen.x
                    - decoded.vertical_origin.x
                        * self.parameters.font_size
                        * self.parameters.horizontal_scale,
                self.pen.y - decoded.vertical_origin.y * self.parameters.font_size,
            ),
        }
    }
}
