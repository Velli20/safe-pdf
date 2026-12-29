//! Parts of a page as they are displayed.

use pdf_graphics::{QuarterTurn, Size, rect::Rect, transform::Transform};

/// A rectangle on a page, seen the way the page is displayed.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DisplayedBox {
    /// The size as displayed.
    pub(crate) size: Size,
    /// Maps coordinates with the origin at the displayed bottom left corner, and `y` pointing up
    /// as displayed, to the user space of the page.
    pub(crate) matrix: Transform,
}

impl DisplayedBox {
    /// The box `bounds`, which is normalized and in user space, on a page displayed turned by
    /// `rotation`.
    pub(crate) fn new(bounds: &Rect, rotation: QuarterTurn) -> Self {
        Self {
            size: bounds.size().quarter_turned(rotation),
            matrix: Transform::from_quarter_turn(rotation, bounds),
        }
    }
}
