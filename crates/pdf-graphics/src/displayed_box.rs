//! Parts of a page as they are displayed.

use crate::{
    QuarterTurn,
    rect::Rect,
    size::Size,
    transform::Transform,
    viewport::{PageViewport, ViewportError},
};

/// A rectangle on a page, seen the way the page is displayed.
///
/// Its edges are finite and its dimensions positive.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplayedBox {
    /// The edges in the user space of the page.
    bounds: Rect,
    /// The clockwise turn that the page is displayed with.
    rotation: QuarterTurn,
}

impl DisplayedBox {
    /// The box `bounds`, in user space, on a page displayed turned by `rotation`.
    ///
    /// Returns `None` unless `bounds` have finite edges and positive dimensions.
    pub fn new(bounds: Rect, rotation: QuarterTurn) -> Option<Self> {
        bounds.is_valid().then_some(Self { bounds, rotation })
    }

    /// The edges in the user space of the page.
    pub fn bounds(&self) -> &Rect {
        &self.bounds
    }

    /// The clockwise turn that the page is displayed with.
    pub fn rotation(&self) -> QuarterTurn {
        self.rotation
    }

    /// The size as displayed.
    pub fn size(&self) -> Size {
        self.bounds.size().quarter_turned(self.rotation)
    }

    /// Maps coordinates with the origin at the displayed bottom left corner, and `y` pointing up
    /// as displayed, to the user space of the page.
    pub fn matrix(&self) -> Transform {
        Transform::from_quarter_turn(self.rotation, &self.bounds)
    }

    /// Fits the box, as displayed, into `device_size` independently along each axis.
    ///
    /// # Errors
    /// Fails when the dimensions are not finite and positive, or the mapping cannot be inverted.
    pub fn viewport(&self, device_size: Size) -> Result<PageViewport, ViewportError> {
        PageViewport::fitting(self, device_size)
    }
}
