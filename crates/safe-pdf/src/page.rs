//! One page of an opened document.

use crate::{CanvasBackend, Error, PageSize};
use pdf_document::page::PdfPage;
use pdf_renderer::{PdfRenderer, RecordedPage};

/// A page of a [`Document`](crate::Document).
#[derive(Clone, Copy)]
pub struct Page<'a> {
    renderer: &'a PdfRenderer,
    index: usize,
    size: PageSize,
}

impl<'a> Page<'a> {
    /// Wraps the page at `index`, whose displayed size is `size`.
    pub(crate) fn new(renderer: &'a PdfRenderer, index: usize, size: PageSize) -> Self {
        Self {
            renderer,
            index,
            size,
        }
    }

    /// Returns the zero-based page index.
    pub fn index(&self) -> usize {
        self.index
    }

    /// Returns the displayed page size in points.
    pub fn size(&self) -> PageSize {
        self.size
    }

    /// Returns the page's text in content order, with line breaks between lines.
    pub fn text(&self) -> Result<String, Error> {
        Ok(self.record(self.size)?.text_layout().text())
    }

    /// Draws the page content (without annotations) onto `backend`, fitted to the
    /// backend's width and height.
    pub fn render<B: CanvasBackend>(&self, backend: &mut B) -> Result<(), Error> {
        Ok(self.renderer.render(backend, self.index)?)
    }

    /// Returns the lower-level page object.
    pub fn pdf_page(&self) -> Result<&'a PdfPage, Error> {
        Ok(self.renderer.page(self.index)?)
    }

    /// Records the page's drawing commands and text for a `device` size.
    pub(crate) fn record(&self, device: PageSize) -> Result<RecordedPage, Error> {
        Ok(self
            .renderer
            .render_page_to_recording(self.index, device.width, device.height)?)
    }
}
