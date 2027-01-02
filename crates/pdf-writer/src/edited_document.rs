//! An existing document together with the changes made to it.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use bytes::Bytes;
use pdf_document::{document::PdfDocument, revised_page::RevisedObjects};
use pdf_document_edit::{edited_objects::EditedObjects, object_editor::ObjectEditor};
use pdf_filter::filter::DecodedStream;
use pdf_object_reader::{
    ObjectReader, dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    stream::StreamObject,
};
use pdf_object_writer::{ObjectRef, ObjectStore};

use crate::{document_assets::DocumentAssets, error::WriteResult, xmp_document::XmpDocument};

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

    /// Changes the current objects.
    pub(crate) fn editor(&mut self) -> ObjectEditor<'_> {
        ObjectEditor::new(&self.source, &mut self.assets.objects)
    }

    /// A reader of the current objects.
    pub(crate) fn reader(&self) -> ObjectReader<EditedObjects<'_>> {
        self.objects().reader()
    }

    /// The entries of the catalog.
    ///
    /// # Errors
    /// Fails as [`EditedObjects::catalog`] does.
    pub(crate) fn catalog(&self) -> WriteResult<Dictionary> {
        Ok(self.objects().catalog()?)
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
        Ok(self.editor().edit_dictionary(id, edit)?)
    }

    /// Changes the entries of the catalog.
    ///
    /// # Errors
    /// Fails as [`EditedObjects::catalog`] does.
    pub(crate) fn edit_catalog(&mut self, edit: impl FnOnce(&mut Dictionary)) -> WriteResult<()> {
        Ok(self.editor().edit_catalog(edit)?)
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

    /// The metadata stream; `None` without a readable one.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read.
    pub(crate) fn metadata_stream(&self) -> WriteResult<Option<XmpDocument>> {
        let data: Option<DecodedStream> = self.reader().lenient(&self.catalog()?, b"Metadata");
        Ok(data.and_then(|DecodedStream(data)| XmpDocument::read(&data)))
    }

    /// Makes viewers show the title instead of the name of the file.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read.
    pub(crate) fn show_title(&mut self) -> WriteResult<()> {
        let catalog = self.catalog()?;
        let known: Option<Dictionary> = self.reader().lenient(&catalog, b"ViewerPreferences");
        let mut preferences = known.unwrap_or_default();
        preferences.insert(b"DisplayDocTitle", ObjectVariant::Boolean(true));
        self.edit_catalog(|catalog| {
            catalog.insert(b"ViewerPreferences", ObjectVariant::Dictionary(preferences));
        })
    }

    /// Every object that the catalog leads to, with the numbers they have.
    ///
    /// # Errors
    /// Fails when there is no catalog or a font cannot be subset.
    pub(crate) fn reachable_objects(&self) -> WriteResult<ObjectStore> {
        let pending = self.pending_fonts()?;
        let objects = self.objects().with_pending(&pending);
        let mut reachable = ObjectStore::default();
        let mut visited = BTreeSet::new();
        let mut found = vec![objects.catalog_object()?];
        while let Some(id) = found.pop() {
            if !visited.insert(id.number) {
                continue;
            }
            let Some(object) = objects.get(id.number) else {
                continue;
            };
            let mut values = vec![object];
            while let Some(value) = values.pop() {
                match value {
                    ObjectVariant::Reference(id) => found.push(*id),
                    ObjectVariant::Array(array) => values.extend(array.iter()),
                    ObjectVariant::Dictionary(entries) => {
                        values.extend(entries.iter().map(|(_, value)| value));
                    }
                    ObjectVariant::Stream(stream) => {
                        values.extend(stream.dictionary.iter().map(|(_, value)| value));
                    }
                    _ => {}
                }
            }
            reachable.replace(id, object.clone());
        }
        Ok(reachable)
    }
}
