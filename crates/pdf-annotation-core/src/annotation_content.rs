//! Live placement of annotation content.
use crate::{
    error::ValidationError,
    models::{AnnotationContent, Point},
    validate::Validate,
};
use pdf_graphics::{Translate, rect::Rect};

impl AnnotationContent {
    /// Live page-space bounds: the stored rectangle, else the one the payload's own
    /// geometry spans.
    ///
    /// # Errors
    /// Returns `InvalidQuads` for markup without quads, `InvalidInk` for ink without
    /// strokes, and `InvalidBounds` when nothing places the annotation or the result is not
    /// a finite, positive rectangle.
    pub fn bounds(&self) -> Result<Rect, ValidationError> {
        let bounds = match self.bounds {
            Some(bounds) => bounds,
            None => self.payload.geometry_bounds(self.style.stroke_overhang())?,
        };
        bounds.validate()?;
        Ok(bounds)
    }

    /// Moves the bounds and every geometry point by `delta`; the caller validates the
    /// result. Page clamping belongs to the host: Core has no page dimensions.
    pub(crate) fn translate(&mut self, delta: Point) {
        self.bounds.translate(delta);
        self.payload.translate(delta);
    }
}
