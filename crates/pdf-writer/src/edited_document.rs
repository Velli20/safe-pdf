//! An existing document together with the changes made to it.

use pdf_document::document::PdfDocument;
use pdf_object_reader::{
    ObjectReadError, ObjectReader, dictionary::Dictionary, object_id::ObjectId,
    object_kind::ObjectKind, object_variant::ObjectVariant,
};

use crate::{
    document_assets::DocumentAssets, edited_objects::EditedObjects, error::WriteResult,
    object_store::ObjectStore,
};

/// A document as edited so far.
pub(crate) struct EditedDocument {
    /// The document as it was read.
    pub(crate) source: PdfDocument,
    /// The added and changed objects, and the fonts and structure of added content.
    pub(crate) assets: DocumentAssets,
}

impl EditedDocument {
    /// Starts without changes to `source`.
    pub(crate) fn new(source: PdfDocument) -> Self {
        let objects = ObjectStore::numbered_above(source.origin().highest_object_number());
        Self {
            source,
            assets: DocumentAssets::new(objects),
        }
    }

    /// The current objects.
    pub(crate) fn objects(&self) -> EditedObjects<'_> {
        EditedObjects::new(&self.source, &self.assets.objects)
    }

    /// A reader of the current objects.
    pub(crate) fn reader(&self) -> ObjectReader<EditedObjects<'_>> {
        self.objects().reader()
    }

    /// The embedded fonts as they would be written now. They are written once editing ends, so
    /// until then content that uses them has to be read with these.
    ///
    /// # Errors
    /// Fails when a font cannot be subset.
    pub(crate) fn pending_fonts(&self) -> WriteResult<ObjectStore> {
        let mut pending = self.assets.objects.scratch();
        if !self.assets.fonts.is_empty() {
            self.assets.fonts.finish(&mut pending)?;
        }
        Ok(pending)
    }

    /// Changes the entries of the dictionary `id`.
    ///
    /// # Errors
    /// Fails when `id` is not a dictionary.
    pub(crate) fn edit_dictionary(
        &mut self,
        id: ObjectId,
        edit: impl FnOnce(&mut Dictionary),
    ) -> WriteResult<()> {
        let mut dictionary = self.reader().read_indirect(id)?;
        edit(&mut dictionary);
        self.assets
            .objects
            .replace(id, ObjectVariant::Dictionary(dictionary));
        Ok(())
    }

    /// The object holding the catalog.
    ///
    /// # Errors
    /// Fails when the trailer holds the catalog itself instead of referring to it.
    pub(crate) fn catalog_object(&self) -> WriteResult<ObjectId> {
        match self.source.origin().trailer().dictionary.get(b"Root") {
            Some(ObjectVariant::Reference(id)) => Ok(*id),
            root => Err(ObjectReadError::TypeMismatch {
                expected: ObjectKind::Reference,
                actual: root.map_or(ObjectKind::Null, ObjectVariant::kind),
            }
            .into()),
        }
    }

    /// The entries of the catalog.
    ///
    /// # Errors
    /// Fails as [`Self::catalog_object`] does, or when the catalog is not a dictionary.
    pub(crate) fn catalog(&self) -> WriteResult<Dictionary> {
        Ok(self.reader().read_indirect(self.catalog_object()?)?)
    }

    /// Changes the entries of the catalog.
    ///
    /// # Errors
    /// Fails as [`Self::catalog`] does.
    pub(crate) fn edit_catalog(&mut self, edit: impl FnOnce(&mut Dictionary)) -> WriteResult<()> {
        self.edit_dictionary(self.catalog_object()?, edit)
    }
}
