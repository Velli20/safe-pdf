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
        // The bottom edge of a rectangle is the one with the greater y.
        let matrix = match rotation {
            QuarterTurn::None => Transform::from_translate(bounds.left, bounds.top),
            QuarterTurn::Clockwise90 => {
                Transform::from_row(0.0, 1.0, -1.0, 0.0, bounds.right, bounds.top)
            }
            QuarterTurn::Half => {
                Transform::from_row(-1.0, 0.0, 0.0, -1.0, bounds.right, bounds.bottom)
            }
            QuarterTurn::Clockwise270 => {
                Transform::from_row(0.0, -1.0, 1.0, 0.0, bounds.left, bounds.bottom)
            }
        };
        Self {
            size: bounds.size().quarter_turned(rotation),
            matrix,
        }
    }
}
