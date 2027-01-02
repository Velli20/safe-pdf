//! An opened PDF document.

use std::sync::Arc;

use crate::{
    DocumentComparison, DocumentOutline, DocumentStructure, Editor, Error, Page, PageSize,
    ResolvedDestination,
};
use pdf_annotation_core::pdf_data::AnnotationDestination;
use pdf_document::{document::PdfDocument, error::PdfReaderError, reader::PdfReader};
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

    /// Reads the bookmarks. What is damaged is left out.
    pub fn outline(&self) -> Result<DocumentOutline, Error> {
        let outline = self.renderer.document().outline();
        Ok(outline.map_err(PdfReaderError::from)?)
    }

    /// Reads the logical structure, which says what the content of the pages is and in which order
    /// it is read. [`Page::reading`] takes it. What is damaged is left out.
    pub fn structure(&self) -> Result<DocumentStructure, Error> {
        Ok(self.renderer.structure()?)
    }

    /// Finds the place that `destination`, as a link or action states it, stands for. `None`
    /// when the document has no such place.
    pub fn resolve_destination(
        &self,
        destination: &AnnotationDestination,
    ) -> Result<Option<ResolvedDestination>, Error> {
        let destinations = self.renderer.document().destinations();
        let destinations = destinations.map_err(PdfReaderError::from)?;
        Ok(destinations.resolve(destination))
    }

    /// Adds the face at `face_index` of the TrueType or OpenType font or collection `file`, for
    /// characters that the fonts of the document and the bundled ones lack, and for fonts that the
    /// document does not embed. [`Page::missing_characters`] tells which characters need one.
    ///
    /// Of all fonts added, the one closest to the font of the text is used, in whatever order they
    /// are added: one of the same family, or with the same widths as it, if there is any. The
    /// bundled ones are used when none is closer. [`Page::substituted_fonts`] tells what is used.
    pub fn add_fallback_font(&self, file: Vec<u8>, face_index: u32) -> Result<(), Error> {
        let fonts = self.renderer.font_system();
        Ok(fonts.add_fallback_font(file, face_index)?)
    }

    /// Prepares to compare the text of this document with that of `after`, a later version or
    /// another document.
    pub fn compare<'a>(&'a self, after: &'a Self) -> DocumentComparison<'a> {
        DocumentComparison::new(self, after)
    }

    /// Starts to change the document, which can then be saved.
    pub fn edit(self) -> Editor {
        let font_system = Arc::clone(self.renderer.font_system());
        Editor::new(self.renderer.into_document(), font_system)
    }

    /// The document as it was read.
    pub(crate) fn into_document(self) -> Arc<PdfDocument> {
        self.renderer.into_document()
    }

    /// Returns the underlying renderer, for access to the lower-level crates.
    pub fn renderer(&self) -> &PdfRenderer {
        &self.renderer
    }
}
