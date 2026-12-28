//! A page that was changed since its document was read.

use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
};

use pdf_content_stream::ContentStream;
use pdf_object_reader::{
    ObjectReader, ObjectSource, ReadResult, dictionary::Dictionary, object_error::ObjectError,
    object_id::ObjectId, object_variant::ObjectVariant, pdf_object::PdfObject,
};

use crate::{
    document::PdfDocument,
    interactive_form::{CatalogForm, InteractiveForm},
    page::PdfPage,
};

/// The objects of a document after changes to it.
///
/// Generations are ignored, as they are when the document is read.
pub struct RevisedObjects {
    /// The document as it was read.
    document: Arc<PdfDocument>,
    /// The added and changed objects by their numbers.
    changed: HashMap<u32, PdfObject>,
}

impl RevisedObjects {
    /// Combines `document` with the objects in `changed`, which replace those of the same number.
    pub fn new(document: Arc<PdfDocument>, changed: HashMap<u32, PdfObject>) -> Self {
        Self { document, changed }
    }
}

impl ObjectSource for RevisedObjects {
    type Error = ObjectError;

    fn read_object(&self, id: ObjectId) -> Result<Option<PdfObject>, Self::Error> {
        match self.changed.get(&id.number) {
            Some(object) => Ok(Some(object.clone())),
            None => self.document.objects().source().read_object(id),
        }
    }
}

/// A page as it is after changes to its document.
///
/// It keeps the objects it was read from, which its resources refer to. The other pages of the
/// document do not have to be read again to draw it.
pub struct RevisedPage {
    /// The page.
    page: PdfPage,
    /// The objects it was read from.
    objects: ObjectReader<RevisedObjects>,
    /// The object of the catalog, if it is one.
    catalog: Option<ObjectId>,
    /// The interactive form, read once it is needed.
    interactive_form: OnceLock<Option<InteractiveForm>>,
}

impl RevisedPage {
    /// Reads the page with `entries`, which include those it inherits, from `objects`. The
    /// object `object_id` holds it.
    ///
    /// # Errors
    /// Fails when `entries` are not those of a page.
    pub fn read(
        object_id: ObjectId,
        entries: Dictionary,
        objects: RevisedObjects,
    ) -> ReadResult<Self> {
        let trailer = &objects.document.origin().trailer().dictionary;
        let catalog = match trailer.get(b"Root") {
            Some(ObjectVariant::Reference(catalog)) => Some(*catalog),
            _ => None,
        };
        let objects = ObjectReader::new(objects);
        let mut page: PdfPage = objects.read(&ObjectVariant::Dictionary(entries))?;
        page.object_id = Some(object_id);
        Ok(Self {
            page,
            objects,
            catalog,
            interactive_form: OnceLock::new(),
        })
    }

    /// The page.
    pub fn page(&self) -> &PdfPage {
        &self.page
    }

    /// The objects it was read from, which its annotations refer to.
    pub fn objects(&self) -> &ObjectReader<RevisedObjects> {
        &self.objects
    }

    /// The interactive form of the document after the changes; `None` when there is none or it
    /// cannot be read.
    pub fn interactive_form(&self) -> Option<&InteractiveForm> {
        let form = self.interactive_form.get_or_init(|| {
            let CatalogForm(form) = self.objects.read_indirect(self.catalog?).ok()?;
            form
        });
        form.as_ref()
    }

    /// Parses the operators of the page's content stream, or returns `None` when the page has no
    /// `/Contents`.
    ///
    /// # Errors
    /// Fails when the content cannot be read.
    pub fn content_stream(&self) -> ReadResult<Option<ContentStream>> {
        self.page
            .contents
            .as_ref()
            .map(|contents| contents.parse(&self.objects))
            .transpose()
    }
}
