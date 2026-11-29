use std::sync::Arc;

use pdf_graphics::{
    AlphaConstant, BlendMode, PathFillType, color::Color, pdf_path::PdfPath, transform::Transform,
};
use pdf_shading::model::Shading;

use crate::{
    CanvasPath,
    canvas_backend::{CanvasBackend, Shader},
    error::PdfCanvasError,
    stroke_style::StrokeStyle,
};

/// The opacity a knockout group composites with.
///
/// The fill and the stroke inside the group already carry their own alpha, so the group
/// itself adds none.
const KNOCKOUT_GROUP_ALPHA: AlphaConstant = AlphaConstant::OPAQUE;

/// The marks a path-painting operation makes, worked out from the graphics state once
/// and reusable for every path painted while that state holds, such as the glyphs of one
/// text run.
pub(crate) struct PreparedPaint {
    /// Whether the path is filled, stroked, or both, and with what.
    operation: PaintOperation,
    /// The blend mode of both the fill and the stroke, or `None` for normal compositing.
    blend_mode: Option<BlendMode>,
}

/// The fill, stroke, or both a path-painting operation applies.
pub(crate) enum PaintOperation {
    /// Fill the path's interior.
    Fill(PaintSource),
    /// Stroke the path's outline.
    Stroke(StrokePaint),
    /// Fill the path's interior, then stroke its outline, as one painting operation.
    FillAndStroke {
        /// The fill.
        fill: PaintSource,
        /// The stroke painted over the fill.
        stroke: StrokePaint,
    },
}

/// What a fill or stroke paints with: a color, optionally through a pattern.
pub(crate) struct PaintSource {
    /// The color, used directly or as the pattern shader's alpha.
    pub(crate) color: Color,
    /// The pattern shader, or `None` to paint the color.
    pub(crate) pattern: Option<PatternShader>,
}

/// A pattern's shader together with the clip it paints inside.
#[derive(Clone)]
pub(crate) struct PatternShader {
    /// The shader to paint through.
    pub(crate) shader: Shader,
    /// The device-space clip of a shading pattern's `/BBox`.
    pub(crate) clip: Option<CanvasPath<'static>>,
}

/// How a prepared stroke paints.
pub(crate) struct StrokePaint {
    /// The stroke color and pattern.
    pub(crate) source: PaintSource,
    /// The line width in stroke space.
    pub(crate) line_width: f32,
    /// Caps, joins, dashes and the stroke-space transform.
    pub(crate) style: StrokeStyle,
}

impl PaintOperation {
    /// Returns the operation that applies `fill` and `stroke`, whichever leave marks, or
    /// `None` when neither does.
    pub(crate) fn combine(fill: Option<PaintSource>, stroke: Option<StrokePaint>) -> Option<Self> {
        match fill {
            Some(fill) => Some(match stroke {
                Some(stroke) => Self::FillAndStroke { fill, stroke },
                None => Self::Fill(fill),
            }),
            None => stroke.map(Self::Stroke),
        }
    }
}

impl PreparedPaint {
    /// Returns the paint that applies `operation` with `blend_mode`.
    pub(crate) const fn new(operation: PaintOperation, blend_mode: Option<BlendMode>) -> Self {
        Self {
            operation,
            blend_mode,
        }
    }

    /// Paints `path` on `backend`.
    ///
    /// # Errors
    /// Propagates backend failures.
    pub(crate) fn paint<B: CanvasBackend>(
        &self,
        backend: &mut B,
        path: &CanvasPath<'_>,
        fill_type: PathFillType,
    ) -> Result<(), PdfCanvasError> {
        match &self.operation {
            PaintOperation::Fill(fill) => fill.fill(backend, path, fill_type, self.blend_mode),
            PaintOperation::Stroke(stroke) => stroke.paint(backend, path, self.blend_mode),
            PaintOperation::FillAndStroke { fill, stroke } => {
                self.paint_fill_and_stroke(backend, path, fill_type, fill, stroke)
            }
        }
    }

    /// Fills `path` with `fill`, then strokes it with `stroke`, as one painting operation.
    ///
    /// When the stroke knocks out the fill, the pair is painted in one group layer that
    /// composites with the backdrop as a whole.
    ///
    /// # Errors
    /// Propagates backend failures.
    fn paint_fill_and_stroke<B: CanvasBackend>(
        &self,
        backend: &mut B,
        path: &CanvasPath<'_>,
        fill_type: PathFillType,
        fill: &PaintSource,
        stroke: &StrokePaint,
    ) -> Result<(), PdfCanvasError> {
        if !self.stroke_knocks_out_fill(stroke) {
            fill.fill(backend, path, fill_type, self.blend_mode)?;
            return stroke.paint(backend, path, self.blend_mode);
        }
        backend.with_group_layer(KNOCKOUT_GROUP_ALPHA.value(), self.blend_mode, |backend| {
            fill.fill(backend, path, fill_type, None)?;
            stroke.paint_knockout(backend, path)
        })
    }

    /// Returns whether `stroke` must knock out the fill beneath it instead of painting
    /// over it.
    ///
    /// A single fill-and-stroke operation paints like a knockout group: the stroke replaces
    /// the fill beneath it and composites with the backdrop alone. That differs from
    /// stroking over the fill only when the stroke is translucent or blended.
    fn stroke_knocks_out_fill(&self, stroke: &StrokePaint) -> bool {
        !stroke.source.color.is_opaque() || self.is_blended()
    }

    /// Returns whether the paint blends with what lies beneath it instead of covering it.
    fn is_blended(&self) -> bool {
        self.blend_mode
            .is_some_and(|mode| mode != BlendMode::Normal)
    }
}

impl PatternShader {
    /// Prepares `shading` painted under `transform`, clipped to its `/BBox`.
    ///
    /// `use_background` paints the shading's `/Background`, which only pattern fills do;
    /// the `sh` operator ignores it.
    ///
    /// # Errors
    /// Returns an error if the shading cannot be prepared or `transform` is invalid.
    pub(crate) fn shading(
        shading: &Shading,
        transform: &Transform,
        use_background: bool,
    ) -> Result<Self, PdfCanvasError> {
        let clip = shading
            .bbox()
            .map(|bbox| CanvasPath::shared(Arc::new(PdfPath::from(bbox)), *transform))
            .transpose()?;
        Ok(Self {
            shader: Shader::Shading(shading.paint(transform, use_background)?),
            clip,
        })
    }
}

impl PaintSource {
    /// Returns the source that paints `color` directly.
    pub(crate) const fn solid(color: Color) -> Self {
        Self {
            color,
            pattern: None,
        }
    }

    /// Returns the source that paints through `pattern`, with `color` as its alpha.
    pub(crate) const fn patterned(color: Color, pattern: PatternShader) -> Self {
        Self {
            color,
            pattern: Some(pattern),
        }
    }

    /// Fills `path` on `backend` with `blend_mode`.
    ///
    /// # Errors
    /// Propagates backend failures.
    pub(crate) fn fill<B: CanvasBackend + ?Sized>(
        &self,
        backend: &mut B,
        path: &CanvasPath<'_>,
        fill_type: PathFillType,
        blend_mode: Option<BlendMode>,
    ) -> Result<(), PdfCanvasError> {
        self.with_clip(backend, |backend, shader| {
            backend.fill_path(path, fill_type, self.color, shader, blend_mode)
        })
    }

    /// Runs `paint` with the pattern's shader, if any, and the backend clipped to the
    /// pattern's clip, restoring the clip afterwards.
    fn with_clip<B: CanvasBackend + ?Sized>(
        &self,
        backend: &mut B,
        paint: impl FnOnce(&mut B, Option<&Shader>) -> Result<(), PdfCanvasError>,
    ) -> Result<(), PdfCanvasError> {
        let Some(pattern) = &self.pattern else {
            return paint(backend, None);
        };
        let Some(clip) = &pattern.clip else {
            return paint(backend, Some(&pattern.shader));
        };
        backend.save()?;
        let result = backend
            .set_clip_region(clip, PathFillType::Winding)
            .and_then(|()| paint(backend, Some(&pattern.shader)));
        backend.restore()?;
        result
    }
}

impl StrokePaint {
    /// Strokes `path` on `backend` with `blend_mode`.
    ///
    /// # Errors
    /// Propagates backend failures.
    fn paint<B: CanvasBackend + ?Sized>(
        &self,
        backend: &mut B,
        path: &CanvasPath<'_>,
        blend_mode: Option<BlendMode>,
    ) -> Result<(), PdfCanvasError> {
        self.source.with_clip(backend, |backend, shader| {
            backend.stroke_path(
                path,
                self.source.color,
                self.line_width,
                &self.style,
                shader,
                blend_mode,
            )
        })
    }

    /// Strokes `path` on `backend`, replacing what lies under the stroke.
    ///
    /// # Errors
    /// Propagates backend failures.
    fn paint_knockout<B: CanvasBackend + ?Sized>(
        &self,
        backend: &mut B,
        path: &CanvasPath<'_>,
    ) -> Result<(), PdfCanvasError> {
        self.source.with_clip(backend, |backend, shader| {
            backend.knockout_stroke(
                path,
                self.source.color,
                self.line_width,
                &self.style,
                shader,
            )
        })
    }
}
