use pdf_content_stream::ContentStream;
use pdf_object_collection::object_collection::ObjectCollection;
use pdf_object_reader::{ObjectReader, ReadResult, dictionary::Dictionary, object_id::ObjectId};
use pdf_optional_content::OptionalContentProperties;

use crate::{
    document_destinations::DocumentDestinations, document_origin::DocumentOrigin,
    document_outline::DocumentOutline, interactive_form::InteractiveForm, page::PdfPage,
};

/// A decoded PDF document with page attributes and resources resolved.
///
/// Page content streams stay unparsed until [`PdfDocument::content_stream`] reads them.
pub struct PdfDocument {
    /// The document's pages, in source order.
    pub pages: Vec<PdfPage>,
    /// The catalog's `/OCProperties`, absent when the document declares no optional
    /// content or its declaration could not be read.
    pub optional_content: Option<OptionalContentProperties>,
    /// The catalog's `/AcroForm`, absent when the document has no interactive form or its
    /// declaration could not be read.
    pub interactive_form: Option<InteractiveForm>,
    /// Owns the typed object cache that the pages' indirect resource handles point into,
    /// and resolves the streams of page contents when they are parsed; dropping it would
    /// expire those handles.
    objects: ObjectReader<ObjectCollection>,
    /// The file the document was read from.
    origin: DocumentOrigin,
}

impl PdfDocument {
    /// Creates a document whose pages' resources were decoded through `objects`.
    pub(crate) fn new(
        pages: Vec<PdfPage>,
        optional_content: Option<OptionalContentProperties>,
        interactive_form: Option<InteractiveForm>,
        objects: ObjectReader<ObjectCollection>,
        origin: DocumentOrigin,
    ) -> Self {
        Self {
            pages,
            optional_content,
            interactive_form,
            objects,
            origin,
        }
    }

    /// Returns the number of pages in the document.
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// Returns the page at the given zero-based position, if present.
    pub fn get_page(&self, index: usize) -> Option<&PdfPage> {
        self.pages.get(index)
    }

    /// Parses the operators of `page`'s content stream, or returns `None` when the page
    /// has no `/Contents`.
    ///
    /// The stream is parsed on every call; callers that draw a page repeatedly should
    /// cache what they produce from it.
    pub fn content_stream(&self, page: &PdfPage) -> ReadResult<Option<ContentStream>> {
        page.contents
            .as_ref()
            .map(|contents| contents.parse(&self.objects))
            .transpose()
    }

    /// Returns the reader over the parsed indirect objects the document was read from.
    pub fn objects(&self) -> &ObjectReader<ObjectCollection> {
        &self.objects
    }

    /// The entries of the catalog.
    fn catalog(&self) -> ReadResult<Dictionary> {
        let trailer = &self.origin.trailer().dictionary;
        self.objects.required(trailer, b"Root")
    }

    /// Reads the places that links and bookmarks can lead to. They are read on every call.
    pub fn destinations(&self) -> ReadResult<DocumentDestinations<'static, &ObjectCollection>> {
        let pages = self.pages.iter().map(|page| page.object_id);
        let pages: Vec<_> = pages
            .map(|page| page.unwrap_or_else(|| ObjectId::new(0, 0)))
            .collect();
        let reader = ObjectReader::new(self.objects.source());
        Ok(DocumentDestinations::read(reader, &self.catalog()?, pages))
    }

    /// Reads the bookmarks. What is damaged is left out.
    pub fn outline(&self) -> ReadResult<DocumentOutline> {
        Ok(DocumentOutline::read(
            &self.catalog()?,
            &self.destinations()?,
        ))
    }

    /// Returns the file the document was read from, for writing an updated revision of it.
    pub fn origin(&self) -> &DocumentOrigin {
        &self.origin
    }
}
