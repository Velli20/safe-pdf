//! PDF graphics-state values retained across saved states.
use pdf_graphics::{CanvasPaint, PaintTarget, color::Color, transform::Transform};
use pdf_resources::{
    pattern::Pattern, resources::Resources, transfer_function::ColorTransferTables,
};
use std::sync::Arc;

use crate::{
    CanvasPath, current_color::CurrentColor, mask_layer::MaskLayer, text_state::CanvasTextState,
};

/// Whether the content being drawn chooses its own colors.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ContentColoring {
    /// Color and color-space operators take effect.
    #[default]
    Colored,
    /// The content is painted in a color chosen outside of it, as in uncolored tiling
    /// pattern cells and Type 3 glyphs started with `d1`, so its color and color-space
    /// operators are ignored. Form XObjects drawn from such content inherit this.
    Uncolored,
}

/// Represents the complete graphics state for a PDF canvas, including
/// transformation, color, stroke, text, and pattern information.
#[derive(Clone)]
pub(crate) struct CanvasState {
    /// The current transformation matrix, mapping user space to device space.
    pub transform: Transform,
    /// Set when a `cm` or a form's `/Matrix` would have made the CTM nonfinite.
    ///
    /// `transform` then keeps its last finite value, and nothing paints or clips until this
    /// state is restored.
    pub nonfinite_transform: bool,
    /// Default user-space mapping of the current content stream, before its `cm` operators.
    pub pattern_parent_transform: Transform,
    /// Selected soft mask and the device transform captured when it was selected.
    pub soft_mask: Option<MaskLayer>,
    /// Transfer tables applied to painted image colors; `None` leaves them unchanged.
    pub transfer: Option<Arc<ColorTransferTables>>,
    /// Paint properties used for paths and text glyphs.
    pub paint: CanvasPaint,
    /// The current text state, encapsulating font, size, and text matrix.
    pub text_state: CanvasTextState,
    /// The current clipping path, if any, restricting drawing to a region.
    pub clip_path: Option<CanvasPath<'static>>,
    /// The current resource dictionary; empty until a content stream supplies one.
    pub resources: Arc<Resources>,
    /// The current color space and pattern for stroking operations.
    pub stroke: CurrentColor,
    /// The current color space and pattern for non-stroking operations.
    pub fill: CurrentColor,
    /// Whether color operators of the current content take effect.
    pub coloring: ContentColoring,
}

impl CanvasState {
    /// Concatenates `matrix` onto the CTM (`CTM' = CTM × matrix`), as `cm` and a form's
    /// `/Matrix` do.
    ///
    /// A product with a nonfinite component maps no point to a device position, so it
    /// leaves the CTM unchanged and sets [`Self::nonfinite_transform`] instead.
    pub(crate) fn concat_transform(&mut self, matrix: &Transform) {
        let transform = self.transform.post_concatenated(matrix);
        if transform.validate().is_ok() {
            self.transform = transform;
        } else {
            self.nonfinite_transform = true;
        }
    }

    /// Returns the transform that maps `pattern` space into logical device space.
    ///
    /// Patterns are anchored to their parent stream's default user space,
    /// independently of later `cm` operators. Paths already use logical
    /// device coordinates, so shaders are prepared in the same coordinates.
    pub(crate) fn pattern_transform(&self, pattern: &Pattern) -> Transform {
        let transform = self.pattern_parent_transform;
        pattern
            .matrix()
            .map_or(transform, |matrix| transform.post_concatenated(matrix))
    }

    /// Returns the color space and pattern selected for `target`.
    pub(crate) const fn current_color(&self, target: PaintTarget) -> &CurrentColor {
        match target {
            PaintTarget::Stroke => &self.stroke,
            PaintTarget::Fill => &self.fill,
        }
    }

    /// Returns the color space and pattern selected for `target`, to change them.
    pub(crate) const fn current_color_mut(&mut self, target: PaintTarget) -> &mut CurrentColor {
        match target {
            PaintTarget::Stroke => &mut self.stroke,
            PaintTarget::Fill => &mut self.fill,
        }
    }

    /// Returns the numeric color `target` paints with, including its alpha constant.
    pub(crate) const fn paint_color(&self, target: PaintTarget) -> Color {
        match target {
            PaintTarget::Stroke => self.paint.stroke_color,
            PaintTarget::Fill => self.paint.fill_color,
        }
    }

    /// Replaces the numeric color `target` paints with, keeping its alpha constant.
    pub(crate) fn set_paint_color(&mut self, target: PaintTarget, color: Color) {
        match target {
            PaintTarget::Stroke => self.paint.set_stroke_color(color),
            PaintTarget::Fill => self.paint.set_fill_color(color),
        }
    }
}

impl Default for CanvasState {
    /// Creates the initial state with the documented rendering defaults.
    fn default() -> Self {
        Self {
            transform: Transform::identity(),
            nonfinite_transform: false,
            pattern_parent_transform: Transform::identity(),
            soft_mask: None,
            transfer: None,
            paint: CanvasPaint::default(),
            text_state: CanvasTextState::default(),
            clip_path: None,
            resources: Arc::default(),
            stroke: CurrentColor::default(),
            fill: CurrentColor::default(),
            coloring: ContentColoring::Colored,
        }
    }
}
