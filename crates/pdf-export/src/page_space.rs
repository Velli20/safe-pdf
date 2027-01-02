//! Pages as they are displayed.

use pdf_document::page::PdfPage;
use pdf_graphics::{rect::Rect, size::Size, transform::Transform};

/// The coordinates of a page as displayed, with the origin in the upper left corner.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PageSpace {
    /// The size of the page.
    pub(crate) size: Size,
    /// Maps the user space of the page to these coordinates.
    pub(crate) from_page: Transform,
}

impl PageSpace {
    /// That of `page`; `None` when it has no usable box.
    pub(crate) fn of(page: &PdfPage) -> Option<Self> {
        let displayed = page.page_bounds(None)?;
        let size = displayed.size();
        let turned_over = Transform::from_row(1.0, 0.0, 0.0, -1.0, 0.0, size.height);
        let to_displayed = displayed.matrix().try_inverse().ok()?;
        Some(Self {
            size,
            from_page: turned_over.post_concatenated(&to_displayed),
        })
    }

    /// Where `area`, in the user space of the page, is displayed.
    pub(crate) fn place(&self, area: &Rect) -> Rect {
        self.from_page.map_rect(area).normalized()
    }
}
