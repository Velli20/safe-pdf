//! How a transparency group's result is composited onto what lies beneath it.

use crate::mask_layer::MaskLayer;
use pdf_graphics::{BlendMode, rect::Rect};

/// The compositing parameters of one transparency group or grouped paint.
///
/// The group's content is painted as one object, then composited onto its backdrop
/// with `blend_mode`, weighted by `alpha` and by the coverage of `mask`.
#[derive(Clone)]
pub struct GroupLayer {
    /// Constant opacity weighting the group's result against its backdrop.
    pub alpha: f32,
    /// Blend mode compositing the group's result; `None` is the Normal blend mode.
    pub blend_mode: Option<BlendMode>,
    /// Soft mask whose coverage weights the group's result against its backdrop.
    pub mask: Option<MaskLayer>,
    /// Whether the content starts from a transparent backdrop rather than the pixels
    /// beneath the group.
    pub isolated: bool,
    /// Device-space rectangle outside which the content paints nothing, or `None` when
    /// it may cover the whole canvas.
    ///
    /// Backends may limit the layer to it; the backdrop outside it stays unchanged.
    pub bounds: Option<Rect>,
}

impl GroupLayer {
    /// Returns whether the content is painted over a copy of the pixels beneath it, so
    /// that blend modes inside the group meet the real backdrop.
    ///
    /// That holds for non-isolated groups composited with the Normal blend mode. A
    /// non-isolated group with another blend mode is composited like an isolated one,
    /// because blending its result needs the backdrop removed from it first.
    pub fn paints_over_backdrop(&self) -> bool {
        !self.isolated && self.blend_mode.is_none()
    }
}
