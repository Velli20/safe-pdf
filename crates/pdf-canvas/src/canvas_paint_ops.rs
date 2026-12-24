use std::sync::Arc;

use pdf_graphics::{DashPattern, PaintMode, PathFillType};

use crate::{
    CanvasPath,
    canvas_backend::CanvasBackend,
    current_color::PaintTarget,
    error::PdfCanvasError,
    pdf_canvas::PdfCanvas,
    prepared_paint::{PaintOperation, PreparedPaint, StrokePaint},
    stroke_style::StrokeStyle,
};

/// What a dash pattern was scaled from: the graphics state's pattern and the factor.
pub(crate) struct ScaledDashKey {
    /// The graphics state's dash pattern.
    ///
    /// Holding the pattern keeps its address unique, so pointer equality identifies it.
    source: Arc<DashPattern>,
    /// The factor the intervals were scaled by.
    scale: f32,
}

impl PartialEq for ScaledDashKey {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.source, &other.source) && self.scale.to_bits() == other.scale.to_bits()
    }
}

impl<B: CanvasBackend> PdfCanvas<'_, B> {
    /// Paints `path` in `mode` with the fill rule `fill_type`, from the current graphics
    /// state.
    ///
    /// # Errors
    /// Returns an error if pattern computation or painting fails.
    pub(crate) fn draw_path(
        &mut self,
        path: &CanvasPath<'_>,
        mode: PaintMode,
        fill_type: PathFillType,
    ) -> Result<(), PdfCanvasError> {
        match self.prepare_paint(mode)? {
            Some(paint) => self.paint_prepared(path, fill_type, &paint),
            None => Ok(()),
        }
    }

    /// Works out the fill and stroke `mode` applies from the current graphics state, or
    /// `None` when neither leaves marks.
    ///
    /// # Errors
    /// Returns an error if pattern computation fails or the dash pattern is invalid.
    pub(crate) fn prepare_paint(
        &mut self,
        mode: PaintMode,
    ) -> Result<Option<PreparedPaint>, PdfCanvasError> {
        let fill = if mode.fills() {
            self.prepare_source(PaintTarget::Fill)?
        } else {
            None
        };
        let stroke = if mode.strokes() {
            self.prepare_stroke()?
        } else {
            None
        };
        let blend_mode = self.state.paint.blend_mode;
        Ok(PaintOperation::combine(fill, stroke)
            .map(|operation| PreparedPaint::new(operation, blend_mode)))
    }

    /// Works out the current stroke, or `None` when the stroke pattern leaves no marks.
    fn prepare_stroke(&mut self) -> Result<Option<StrokePaint>, PdfCanvasError> {
        let Some(source) = self.prepare_source(PaintTarget::Stroke)? else {
            return Ok(None);
        };
        let scale = self.state.transform.area_scale();
        let dash_pattern = match self.state.paint.line.dash.clone() {
            Some(dash) => Some(self.scaled_dash(dash, scale)?),
            None => None,
        };
        let state = &self.state;
        Ok(Some(StrokePaint {
            source,
            line_width: state.paint.line.width * scale,
            style: StrokeStyle::new(&state.paint.line, &state.transform, dash_pattern),
        }))
    }

    /// Returns `source` scaled by `scale` into stroke space, reusing the last result
    /// while strokes keep the same dash at the same scale.
    ///
    /// # Errors
    /// Returns an error if the scaled intervals are invalid.
    fn scaled_dash(
        &mut self,
        source: Arc<DashPattern>,
        scale: f32,
    ) -> Result<Arc<DashPattern>, PdfCanvasError> {
        let key = ScaledDashKey { source, scale };
        if let Some(scaled) = self.scaled_dashes.get(&key) {
            return Ok(Arc::clone(scaled));
        }
        let scaled = Arc::new(key.source.scaled(scale)?);
        self.scaled_dashes.insert(key, Arc::clone(&scaled));
        Ok(scaled)
    }

    /// Paints `path` with `paint` through the current soft mask.
    ///
    /// # Errors
    /// Propagates backend failures.
    pub(crate) fn paint_prepared(
        &mut self,
        path: &CanvasPath<'_>,
        fill_type: PathFillType,
        paint: &PreparedPaint,
    ) -> Result<(), PdfCanvasError> {
        self.with_soft_mask(|backend| paint.paint(backend, path, fill_type))
    }
}
