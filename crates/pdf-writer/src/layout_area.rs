//! The part of a page that content is arranged in.

use pdf_graphics::{DisplayedBox, Size, rect::Rect, transform::Transform};

use crate::{
    error::{WriteError, WriteResult},
    page::PageSetup,
};

/// How far content may exceed the space it has, in points, since sums of its sizes are inexact.
pub(crate) const TOLERANCE: f32 = 0.01;

/// What is wrong when margins leave nothing of a page.
const NO_SPACE: WriteError = WriteError::ContentTooLarge("the margins leave no space");

/// The part of a page between its margins, as the page is displayed.
pub(crate) struct ContentArea {
    /// The size.
    pub(crate) size: Size,
    /// The distance from the left edge of the displayed page.
    pub(crate) left: f32,
    /// The distance of the top from the bottom edge of the displayed page.
    pub(crate) top: f32,
    /// The space on each side of it, in points.
    pub(crate) margins: Rect,
    /// Maps the displayed page, with its bottom left corner at the origin, to the user space
    /// of the page.
    pub(crate) matrix: Transform,
}

impl ContentArea {
    /// The area `margins` leave on a page.
    ///
    /// # Errors
    /// Fails when they leave nothing.
    pub(crate) fn new(setup: &PageSetup, margins: &Rect) -> WriteResult<Self> {
        let page = setup.geometry().visible_box();
        let displayed = page.and_then(|page| DisplayedBox::new(page, setup.rotation));
        Self::within(&displayed.ok_or(NO_SPACE)?, margins)
    }

    /// The area `margins` leave on a page displayed as `displayed`.
    ///
    /// # Errors
    /// Fails when they leave nothing.
    pub(crate) fn within(displayed: &DisplayedBox, margins: &Rect) -> WriteResult<Self> {
        let displayed_size = displayed.size();
        let size = Size {
            width: displayed_size.width - margins.left - margins.right,
            height: displayed_size.height - margins.top - margins.bottom,
        };
        if size.width > 0.0 && size.height > 0.0 {
            return Ok(Self {
                size,
                left: margins.left,
                top: displayed_size.height - margins.top,
                margins: *margins,
                matrix: displayed.matrix(),
            });
        }
        Err(NO_SPACE)
    }
}
