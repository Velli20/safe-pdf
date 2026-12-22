//! An opened PDF document.

use crate::{Error, Page, PageSize, WriterOptions};
use pdf_document::reader::PdfReader;
use pdf_renderer::PdfRenderer;

/// An opened PDF document, ready to inspect and render.
pub struct Document {
    renderer: PdfRenderer,
}

impl Document {
    /// Opens an unencrypted document, or one that opens with an empty user password.
    pub fn open(bytes: Vec<u8>) -> Result<Self, Error> {
        let document = PdfReader.read_from_bytes(bytes, None)?;
        Ok(Self {
            renderer: PdfRenderer::new(document),
        })
    }

    /// Opens an encrypted document with a user or owner `password`.
    pub fn open_with_password(bytes: Vec<u8>, password: &[u8]) -> Result<Self, Error> {
        let document = PdfReader.read_from_bytes(bytes, Some(password))?;
        Ok(Self {
            renderer: PdfRenderer::new(document),
        })
    }

    /// Returns the number of pages.
    pub fn page_count(&self) -> usize {
        self.renderer.document().page_count()
    }

    /// Returns the page at zero-based `index`.
    pub fn page(&self, index: usize) -> Result<Page<'_>, Error> {
        let page = self
            .renderer
            .document()
            .get_page(index)
            .ok_or(Error::PageOutOfRange {
                index,
                count: self.page_count(),
            })?;
        let size = page.page_size().ok_or(Error::MissingPageBox { index })?;
        let size = PageSize {
            width: size.width,
            height: size.height,
        };
        Ok(Page::new(&self.renderer, index, size))
    }

    /// Iterates the pages in order; a page without a valid page box yields an error.
    pub fn pages(&self) -> impl Iterator<Item = Result<Page<'_>, Error>> {
        (0..self.page_count()).map(|index| self.page(index))
    }

    /// Extracts the pages at zero-based `page_indices` into a new standalone PDF.
    ///
    /// Pages appear in the order given by `page_indices`. Shared indirect resources
    /// across extracted pages are copied once and reused.
    pub fn extract_pages(&self, page_indices: &[usize]) -> Result<Vec<u8>, Error> {
        Ok(pdf_writer::extract_pages(
            self.renderer.document(),
            page_indices,
            WriterOptions::default(),
        )?)
    }

    /// Merges all pages from `documents` (in document and page order) into a single PDF.
    pub fn merge(documents: &[&Self]) -> Result<Vec<u8>, Error> {
        let raw_docs: Vec<_> = documents
            .iter()
            .map(|doc| doc.renderer.document())
            .collect();
        Ok(pdf_writer::merge_documents(
            &raw_docs,
            WriterOptions::default(),
        )?)
    }

    /// Returns the underlying renderer, for access to the lower-level crates.
    pub fn renderer(&self) -> &PdfRenderer {
        &self.renderer
    }
}
