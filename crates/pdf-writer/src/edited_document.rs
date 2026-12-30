//! An existing document together with the changes made to it.

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use bytes::Bytes;
use pdf_document::{
    document::PdfDocument, document_destinations::DocumentDestinations,
    revised_page::RevisedObjects,
};
use pdf_object_reader::{
    ObjectReadError, ObjectReader, dictionary::Dictionary, object_id::ObjectId,
    object_kind::ObjectKind, object_variant::ObjectVariant, stream::StreamObject,
};
use pdf_object_writer::{ObjectRef, ObjectStore};

use crate::{
    document_assets::DocumentAssets, edited_objects::EditedObjects, error::WriteResult,
    field_ancestry::FieldAncestry, stored_field::StoredField,
};

/// The places in an edited document.
pub(crate) type EditedPlaces<'a> = DocumentDestinations<'a, EditedObjects<'a>>;

/// A document as edited so far.
#[derive(Clone)]
pub(crate) struct EditedDocument {
    /// The document as it was read.
    pub(crate) source: Arc<PdfDocument>,
    /// The added and changed objects, and the fonts and structure of added content.
    pub(crate) assets: DocumentAssets,
    /// The streams that hold the rewritten content of pages, by the object of the page. Only
    /// that page uses them.
    pub(crate) rewritten_contents: BTreeMap<ObjectId, ObjectRef<StreamObject>>,
    /// The form XObjects that were copied to change one use of them. Only one operator paints
    /// each, in content that is itself drawn once.
    pub(crate) single_use_forms: BTreeSet<ObjectId>,
}

impl EditedDocument {
    /// Starts without changes to `source`.
    pub(crate) fn new(source: Arc<PdfDocument>) -> Self {
        let objects = ObjectStore::numbered_above(source.origin().highest_object_number());
        Self {
            source,
            assets: DocumentAssets::new(objects),
            rewritten_contents: BTreeMap::new(),
            single_use_forms: BTreeSet::new(),
        }
    }

    /// The current objects.
    pub(crate) fn objects(&self) -> EditedObjects<'_> {
        EditedObjects::new(&self.source, &self.assets.objects)
    }

    /// Whether there is an object `id` that is not null.
    pub(crate) fn has_object(&self, id: ObjectId) -> bool {
        let object = self.objects().get(id.number);
        object.is_some_and(|object| *object != ObjectVariant::Null)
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

    /// The current objects, including the embedded fonts as they would be written now, for
    /// reading that outlasts later changes.
    ///
    /// # Errors
    /// Fails when a font cannot be subset.
    pub(crate) fn revised_objects(&self) -> WriteResult<RevisedObjects> {
        let pending = self.pending_fonts()?;
        let changed = self.assets.objects.shared().chain(pending.shared());
        let changed = changed
            .map(|(id, object)| (id.number, object.clone()))
            .collect();
        Ok(RevisedObjects::new(Arc::clone(&self.source), changed))
    }

    /// Makes `content` the content of the page `page` alone, whose entries are `entries`.
    ///
    /// The stream of an earlier rewrite is replaced, so that streams no longer used do not
    /// collect.
    ///
    /// # Errors
    /// Fails when no object numbers are left.
    pub(crate) fn rewrite_contents(
        &mut self,
        page: ObjectId,
        entries: &mut Dictionary,
        content: Bytes,
    ) -> WriteResult<()> {
        let objects = &mut self.assets.objects;
        let earlier = self.rewritten_contents.get(&page).filter(|earlier| {
            entries.get(b"Contents") == Some(&ObjectVariant::Reference(earlier.id()))
        });
        if let Some(earlier) = earlier {
            let content = StreamObject::new(0, 0, Dictionary::default(), content);
            objects.fill(*earlier, &content)?;
            return Ok(());
        }
        let added = objects.add_stream(content)?;
        entries.insert(b"Contents", ObjectVariant::Reference(added.id()));
        self.rewritten_contents.insert(page, added);
        Ok(())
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

    /// Changes the form field, group or widget that the object `id` holds.
    ///
    /// # Errors
    /// Fails when `id` is not a dictionary.
    pub(crate) fn edit_field(
        &mut self,
        id: ObjectId,
        edit: impl FnOnce(&mut StoredField),
    ) -> WriteResult<()> {
        let mut node = StoredField::read(id, &self.reader())?;
        edit(&mut node);
        self.assets
            .objects
            .replace(id, ObjectVariant::Dictionary(node.entries));
        Ok(())
    }

    /// Makes `entries` the dictionary `id`, unless it is the same already.
    pub(crate) fn replace_if_changed(&mut self, id: ObjectId, entries: Dictionary) {
        let entries = ObjectVariant::Dictionary(entries);
        if self.objects().get(id.number) != Some(&entries) {
            self.assets.objects.replace(id, entries);
        }
    }

    /// The object holding the field that the widget `widget` displays: the widget itself if it
    /// has a name, or nothing readable above it, and the one above otherwise.
    ///
    /// # Errors
    /// Fails when the widget cannot be read.
    pub(crate) fn field_of(&self, widget: ObjectId) -> WriteResult<ObjectId> {
        let reader = self.reader();
        let node = StoredField::read(widget, &reader)?;
        if node.is_named() {
            return Ok(widget);
        }
        let field = FieldAncestry::above(&node.entries, &reader).next();
        Ok(field.and_then(|field| field.object).unwrap_or(widget))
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

    /// The places that links and bookmarks can lead to, on the pages `pages`.
    ///
    /// # Errors
    /// Fails as [`Self::catalog`] does.
    pub(crate) fn destinations<'a>(
        &'a self,
        pages: impl Into<Cow<'a, [ObjectId]>>,
    ) -> WriteResult<EditedPlaces<'a>> {
        let catalog = self.catalog()?;
        Ok(DocumentDestinations::read(self.reader(), &catalog, pages))
    }

    /// Changes the entries of the catalog.
    ///
    /// # Errors
    /// Fails as [`Self::catalog`] does.
    pub(crate) fn edit_catalog(&mut self, edit: impl FnOnce(&mut Dictionary)) -> WriteResult<()> {
        self.edit_dictionary(self.catalog_object()?, edit)
    }
}
