//! The part of a page that content is arranged in.

use pdf_graphics::{QuarterTurn, Size, transform::Transform};

use crate::{
    error::{WriteError, WriteResult},
    layout_flow::Margins,
    page::PageSetup,
};

/// How far content may exceed the space it has, in points, since sums of its sizes are inexact.
pub(crate) const TOLERANCE: f32 = 0.01;

/// The part of a page between its margins, as the page is displayed.
pub(crate) struct ContentArea {
    /// The size.
    pub(crate) size: Size,
    /// The distance from the left edge of the displayed page.
    pub(crate) left: f32,
    /// The distance of the top from the bottom edge of the displayed page.
    pub(crate) top: f32,
    /// The space around it.
    pub(crate) margins: Margins,
    /// Maps the displayed page, with its bottom left corner at the origin, to the user space
    /// of the page.
    pub(crate) matrix: Transform,
}

impl ContentArea {
    /// The area `margins` leave on a page.
    ///
    /// # Errors
    /// Fails when they leave nothing.
    pub(crate) fn new(setup: &PageSetup, margins: &Margins) -> WriteResult<Self> {
        let media = setup.media_box.normalized();
        // Viewers ignore a crop box outside the medium.
        let page = setup
            .crop_box
            .and_then(|crop| crop.normalized().intersection(&media))
            .unwrap_or(media);
        let is_sideways = matches!(
            setup.rotation,
            QuarterTurn::Clockwise90 | QuarterTurn::Clockwise270
        );
        let displayed = if is_sideways {
            Size {
                width: page.height(),
                height: page.width(),
            }
        } else {
            page.size()
        };
        // The bottom edge of a rectangle is the one with the greater y.
        let matrix = match setup.rotation {
            QuarterTurn::None => Transform::from_translate(page.left, page.top),
            QuarterTurn::Clockwise90 => {
                Transform::from_row(0.0, 1.0, -1.0, 0.0, page.right, page.top)
            }
            QuarterTurn::Half => Transform::from_row(-1.0, 0.0, 0.0, -1.0, page.right, page.bottom),
            QuarterTurn::Clockwise270 => {
                Transform::from_row(0.0, -1.0, 1.0, 0.0, page.left, page.bottom)
            }
        };
        let size = Size {
            width: displayed.width - margins.left - margins.right,
            height: displayed.height - margins.top - margins.bottom,
        };
        if size.width > 0.0 && size.height > 0.0 {
            return Ok(Self {
                size,
                left: margins.left,
                top: displayed.height - margins.top,
                margins: *margins,
                matrix,
            });
        }
        Err(WriteError::ContentTooLarge("the margins leave no space"))
    }
}
