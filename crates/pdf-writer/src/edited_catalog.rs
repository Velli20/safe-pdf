//! Changes to the catalog of an existing document.

use pdf_document::document::PdfDocument;
use pdf_object_reader::{
    ObjectReadError, dictionary::Dictionary, object_id::ObjectId, object_kind::ObjectKind,
    object_variant::ObjectVariant,
};

use crate::{edited_objects::EditedObjects, error::WriteResult, object_store::ObjectStore};

/// The current catalog of an edited document, with every entry it has.
pub(crate) struct EditedCatalog {
    /// The object holding the catalog.
    pub(crate) object: ObjectId,
    /// The entries.
    pub(crate) dictionary: Dictionary,
}

impl EditedCatalog {
    /// The object holding the catalog of `document`.
    ///
    /// # Errors
    /// Fails when the trailer holds the catalog itself instead of referring to it.
    pub(crate) fn locate(document: &PdfDocument) -> WriteResult<ObjectId> {
        match document.origin().trailer().dictionary.get(b"Root") {
            Some(ObjectVariant::Reference(id)) => Ok(*id),
            root => Err(ObjectReadError::TypeMismatch {
                expected: ObjectKind::Reference,
                actual: root.map_or(ObjectKind::Null, ObjectVariant::kind),
            }
            .into()),
        }
    }

    /// Reads the catalog of `document` with the changes in `objects`.
    ///
    /// # Errors
    /// Fails as [`Self::locate`] does, or when the catalog is not a dictionary.
    pub(crate) fn read(document: &PdfDocument, objects: &ObjectStore) -> WriteResult<Self> {
        let object = Self::locate(document)?;
        let reader = EditedObjects::new(document, objects).reader();
        Ok(Self {
            object,
            dictionary: reader.read_indirect(object)?,
        })
    }

    /// Replaces the document's catalog with this one.
    pub(crate) fn write(self, objects: &mut ObjectStore) {
        objects.replace(self.object, ObjectVariant::Dictionary(self.dictionary));
    }
}
