//! Changes to the objects of an existing document.

use pdf_document::document::PdfDocument;
use pdf_object_reader::{
    ObjectReader, dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
};
use pdf_object_writer::ObjectStore;

use crate::{edited_objects::EditedObjects, error::DocumentEditResult, stored_field::StoredField};

/// Changes the objects of a document. The changed ones are kept apart from the document.
pub struct ObjectEditor<'a> {
    /// The document as it was read.
    document: &'a PdfDocument,
    /// The added and changed objects.
    pub changed: &'a mut ObjectStore,
}

impl<'a> ObjectEditor<'a> {
    /// Changes `document`, of which the objects in `changed` were changed before.
    pub fn new(document: &'a PdfDocument, changed: &'a mut ObjectStore) -> Self {
        Self { document, changed }
    }

    /// The current objects.
    pub fn objects(&self) -> EditedObjects<'_> {
        EditedObjects::new(self.document, self.changed)
    }

    /// A reader of the current objects.
    pub fn reader(&self) -> ObjectReader<EditedObjects<'_>> {
        self.objects().reader()
    }

    /// Changes the entries of the dictionary `id`.
    ///
    /// # Errors
    /// Fails when `id` is not a dictionary.
    pub fn edit_dictionary(
        &mut self,
        id: ObjectId,
        edit: impl FnOnce(&mut Dictionary),
    ) -> DocumentEditResult<()> {
        let mut dictionary = self.reader().read_indirect(id)?;
        edit(&mut dictionary);
        self.changed
            .replace(id, ObjectVariant::Dictionary(dictionary));
        Ok(())
    }

    /// Changes the form field, group or widget that the object `id` holds.
    ///
    /// # Errors
    /// Fails when `id` is not a dictionary.
    pub(crate) fn edit_field(
        &mut self,
        id: ObjectId,
        edit: impl FnOnce(&mut StoredField),
    ) -> DocumentEditResult<()> {
        let mut field = StoredField::read(id, &self.reader())?;
        edit(&mut field);
        self.changed
            .replace(id, ObjectVariant::Dictionary(field.entries));
        Ok(())
    }

    /// Changes the entries of the catalog.
    ///
    /// # Errors
    /// Fails as [`EditedObjects::catalog`] does.
    pub fn edit_catalog(&mut self, edit: impl FnOnce(&mut Dictionary)) -> DocumentEditResult<()> {
        self.edit_dictionary(self.objects().catalog_object()?, edit)
    }

    /// Makes `entries` the dictionary `id`, unless it is the same already.
    pub(crate) fn replace_if_changed(&mut self, id: ObjectId, entries: Dictionary) {
        let entries = ObjectVariant::Dictionary(entries);
        if self.objects().get(id.number) != Some(&entries) {
            self.changed.replace(id, entries);
        }
    }
}
