//! The objects of an existing document with the changes made to it.

use std::convert::Infallible;

use pdf_document::document::PdfDocument;
use pdf_object_reader::{
    ObjectReader, ObjectSource, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_object::PdfObject,
};

use crate::object_store::ObjectStore;

/// Looks objects up among the changed ones first, then in the source document.
///
/// Generations are ignored, as they are when the document is read.
#[derive(Clone, Copy)]
pub(crate) struct EditedObjects<'a> {
    /// The document as it was read.
    document: &'a PdfDocument,
    /// The added and changed objects.
    changed: &'a ObjectStore,
}

impl<'a> EditedObjects<'a> {
    /// Combines `document` with the objects in `changed`.
    pub(crate) fn new(document: &'a PdfDocument, changed: &'a ObjectStore) -> Self {
        Self { document, changed }
    }

    /// A reader of the document's current state. It caches what it reads, so it must not be
    /// kept across changes, which the borrow of the changed objects ensures.
    pub(crate) fn reader(self) -> ObjectReader<Self> {
        ObjectReader::new(self)
    }

    /// The object `number`, or `None` when there is none.
    pub(crate) fn get(self, number: u32) -> Option<&'a ObjectVariant> {
        self.changed
            .get(number)
            .or_else(|| self.document.objects().source().get(number))
    }
}

impl ObjectSource for EditedObjects<'_> {
    type Error = Infallible;

    fn read_object(&self, id: ObjectId) -> Result<Option<PdfObject>, Self::Error> {
        Ok(self.get(id.number).cloned().map(PdfObject::new))
    }
}
