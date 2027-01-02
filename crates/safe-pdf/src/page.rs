//! One page of an opened document.

use crate::{CanvasBackend, DocumentStructure, Error, MissingCharacters};
use pdf_document::page::PdfPage;
use pdf_page_content::{PageReading, PageScan, SubstitutedFonts, TextMatch, TextQuery};
use pdf_renderer::{PdfRenderer, RecordedPage};

/// A page's displayed size in PDF points (1/72 inch), after its `/Rotate`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageSize {
    /// Horizontal extent in points.
    pub width: f32,
    /// Vertical extent in points.
    pub height: f32,
}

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

    /// Finds `query` in the text of the page, without drawing it. Positions are in the
    /// coordinates of the unrotated page. Text that continues on another line is not found.
    pub fn find(&self, query: &TextQuery) -> Result<Vec<TextMatch>, Error> {
        Ok(self.renderer.page_text(self.index)?.find(query))
    }

    /// Reads what the page says in the order it is read, by `structure`, that of its document. Each
    /// part has its role and place, as readers need it that cannot see the page.
    pub fn reading(&self, structure: &DocumentStructure) -> Result<PageReading, Error> {
        Ok(self.renderer.page_reading(self.index, structure)?)
    }

    /// Returns the characters of the page, without annotations, that no available font can draw.
    /// [`Document::add_fallback_font`](crate::Document::add_fallback_font) adds a font for them.
    pub fn missing_characters(&self) -> Result<MissingCharacters, Error> {
        Ok(self.renderer.missing_characters(self.index, &[])?)
    }

    /// Returns the fonts that are drawn instead of those the page, without annotations, asks for,
    /// because the document does not embed them or they lack characters. Fonts added with
    /// [`Document::add_fallback_font`](crate::Document::add_fallback_font) are used where they are
    /// closer than the bundled ones.
    pub fn substituted_fonts(&self) -> Result<SubstitutedFonts, Error> {
        Ok(self.renderer.substituted_fonts(self.index, &[])?)
    }

    /// Finds out whether the page consists of a scan, and whether it has text to search.
    pub fn scan(&self) -> Result<PageScan, Error> {
        Ok(self.renderer.page_scan(self.index)?)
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
