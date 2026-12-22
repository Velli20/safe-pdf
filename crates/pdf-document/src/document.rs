use pdf_content_stream::ContentStream;
use pdf_object_collection::object_collection::ObjectCollection;
use pdf_object_reader::{
    ObjectReader, ReadResult, dictionary::Dictionary, object_id::ObjectId, version::Version,
};
use pdf_optional_content::OptionalContentProperties;

use crate::{interactive_form::InteractiveForm, page::PdfPage};

/// Document-level metadata captured from the PDF header, trailer, and page tree.
pub(crate) struct DocumentMetadata {
    /// The PDF header version (defaulting to 1.7 when the header omits one).
    pub(crate) version: Version,
    /// The indirect object ID of the catalog (`/Root`), if referenced indirectly.
    pub(crate) root_id: Option<ObjectId>,
    /// The indirect object ID of each leaf page, parallel to [`PdfDocument::pages`].
    pub(crate) page_ids: Vec<Option<ObjectId>>,
    /// The indirect object ID of the trailer `/Info` dictionary, if referenced indirectly.
    pub(crate) info_id: Option<ObjectId>,
    /// The decoded trailer `/Info` dictionary, if present and readable.
    pub(crate) info: Option<Dictionary>,
}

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
    /// Header and trailer metadata captured when the document was read.
    metadata: DocumentMetadata,
}

impl PdfDocument {
    /// Creates a document whose pages' resources were decoded through `objects`.
    pub(crate) fn new(
        pages: Vec<PdfPage>,
        optional_content: Option<OptionalContentProperties>,
        interactive_form: Option<InteractiveForm>,
        objects: ObjectReader<ObjectCollection>,
        metadata: DocumentMetadata,
    ) -> Self {
        Self {
            pages,
            optional_content,
            interactive_form,
            objects,
            metadata,
        }
    }

    /// Returns the PDF version declared in the document header.
    pub fn version(&self) -> Version {
        Version::new(self.metadata.version.major(), self.metadata.version.minor())
    }

    /// Returns the indirect object ID of the document catalog (`/Root`), if it was
    /// referenced indirectly from the trailer.
    pub fn root_id(&self) -> Option<ObjectId> {
        self.metadata.root_id
    }

    /// Returns the indirect object ID of the page at zero-based `index`, if known.
    pub fn page_object_id(&self, index: usize) -> Option<ObjectId> {
        self.metadata.page_ids.get(index).copied().flatten()
    }

    /// Returns the indirect object IDs of all pages, parallel to [`Self::pages`].
    pub fn page_object_ids(&self) -> &[Option<ObjectId>] {
        &self.metadata.page_ids
    }

    /// Returns the trailer `/Info` dictionary, if present.
    pub fn info(&self) -> Option<&Dictionary> {
        self.metadata.info.as_ref()
    }

    /// Returns the indirect object ID of the trailer `/Info` dictionary, if referenced
    /// indirectly.
    pub fn info_id(&self) -> Option<ObjectId> {
        self.metadata.info_id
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
}
