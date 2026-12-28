//! The objects that hold the annotations of an edited document.

use std::collections::{BTreeMap, HashMap};

use pdf_annotation_core::{
    fields::FieldId,
    models::{Annotation, AnnotationId},
};
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
};
use pdf_object_writer::ObjectRef;

use crate::{
    annotation_baseline::AnnotationBaseline,
    annotation_object::AnnotationObject,
    edited_annotation_list::EditedAnnotationList,
    edited_annotations::EditedAnnotations,
    edited_document::EditedDocument,
    edited_field::EditedField,
    edited_page_tree::EditedPageTree,
    entry_changes::EntryChanges,
    error::{WriteError, WriteResult},
};

/// Finds the objects of existing annotations and fields, and collects new annotations.
pub(crate) struct AnnotationStore<'a> {
    /// The document.
    pub(crate) document: &'a mut EditedDocument,
    /// The current page tree.
    tree: &'a EditedPageTree,
    /// The annotations and fields before and after they were edited.
    edits: &'a EditedAnnotations<'a>,
    /// The lists of annotations read so far, by page. A page can be listed more than once.
    lists: BTreeMap<ObjectId, EditedAnnotationList>,
    /// The objects of the annotations located or created so far.
    located: HashMap<AnnotationId, ObjectId>,
    /// The objects of the existing fields located so far, which can no longer be found once
    /// their widgets are removed.
    located_fields: BTreeMap<FieldId, ObjectId>,
    /// The new annotations. A popup still changes the annotation it belongs to.
    created: BTreeMap<ObjectId, AnnotationObject>,
}

impl<'a> AnnotationStore<'a> {
    /// Starts with nothing located.
    pub(crate) fn new(
        document: &'a mut EditedDocument,
        tree: &'a EditedPageTree,
        edits: &'a EditedAnnotations<'a>,
    ) -> Self {
        Self {
            document,
            tree,
            edits,
            lists: BTreeMap::new(),
            located: HashMap::new(),
            located_fields: BTreeMap::new(),
            created: BTreeMap::new(),
        }
    }

    /// The annotations of the page `annotation` is on.
    ///
    /// # Errors
    /// Fails when the document had no such page.
    pub(crate) fn list(
        &mut self,
        annotation: &Annotation,
    ) -> WriteResult<&mut EditedAnnotationList> {
        let index = AnnotationBaseline::page_index(annotation);
        let page = self.tree.numbered_pages.get(index);
        let page = *page.ok_or(WriteError::PageOutOfRange(index))?;
        Ok(self.lists.entry(page).or_insert_with(|| {
            EditedAnnotationList::load(page, self.tree.lists(page), self.document)
        }))
    }

    /// The object of an existing or new annotation; `None` when it is on a removed page and
    /// was not written.
    ///
    /// # Errors
    /// Fails when the document had no such page or no object numbers are left.
    pub(crate) fn locate(&mut self, annotation: &Annotation) -> WriteResult<Option<ObjectId>> {
        if let Some(object) = self.located.get(&annotation.id) {
            return Ok(Some(*object));
        }
        let Some(position) = self.edits.source_position(annotation.id) else {
            return Ok(None);
        };
        let element = self.list(annotation)?.element_at(position);
        let object = match element {
            Some(ObjectVariant::Reference(id)) => Some(*id),
            Some(value) => {
                // One stored in the list itself becomes an object.
                let value = value.clone();
                let id = self.document.assets.objects.allocate()?;
                self.document.assets.objects.replace(id, value);
                self.list(annotation)?.refer_to(position, id);
                Some(id)
            }
            None => None,
        };
        if let Some(object) = object {
            self.located.insert(annotation.id, object);
        }
        Ok(object)
    }

    /// The object of the annotation `parent`, which a popup belongs to.
    ///
    /// # Errors
    /// Fails as [`Self::locate`] does.
    pub(crate) fn locate_parent(
        &mut self,
        parent: Option<AnnotationId>,
    ) -> WriteResult<Option<ObjectId>> {
        let Some(parent) = parent else {
            return Ok(None);
        };
        if let Some(object) = self.located.get(&parent) {
            return Ok(Some(*object));
        }
        match self.edits.before.annotation(parent) {
            Some(parent) => self.locate(parent),
            None => Ok(None),
        }
    }

    /// The object holding the existing field `id`: that of its widget if the widget has a
    /// name, or no field above it, and the one above otherwise.
    ///
    /// # Errors
    /// Fails as [`Self::locate`] does, or when the widget cannot be read.
    pub(crate) fn locate_field(&mut self, id: FieldId) -> WriteResult<Option<ObjectId>> {
        if let Some(object) = self.located_fields.get(&id) {
            return Ok(Some(*object));
        }
        // Widgets of removed pages can be gone while others are left.
        let mut located = None;
        for widget in self.edits.before.widgets(id) {
            located = self.locate(widget)?;
            if located.is_some() {
                break;
            }
        }
        let Some(object) = located else {
            return Ok(None);
        };
        let reader = self.document.reader();
        let entries: Dictionary = reader.read_indirect(object)?;
        let has_parent = reader
            .optional::<Dictionary>(&entries, b"Parent")?
            .is_some();
        let field = match entries.get(b"Parent") {
            Some(ObjectVariant::Reference(parent)) if has_parent && entries.get(b"T").is_none() => {
                *parent
            }
            _ => object,
        };
        self.located_fields.insert(id, field);
        Ok(Some(field))
    }

    /// The field `id` with its changes; `None` when it is a new or deleted one.
    ///
    /// # Errors
    /// Fails as [`Self::locate_field`] does.
    pub(crate) fn field(&mut self, id: FieldId) -> WriteResult<Option<EditedField>> {
        let edits = self.edits;
        let (Some(before), Some(after)) = (edits.before.field(id), edits.after.field(id)) else {
            return Ok(None);
        };
        let object = self.locate_field(id)?;
        let widgets = edits.before.widgets(id).iter().copied();
        Ok(object.map(|object| EditedField::new(object, before, after, widgets)))
    }

    /// Reserves an object for the new annotation `annotation`.
    ///
    /// # Errors
    /// Fails when no object numbers are left.
    pub(crate) fn create(
        &mut self,
        annotation: AnnotationObject,
    ) -> WriteResult<ObjectRef<AnnotationObject>> {
        let reference = self.document.assets.objects.reserve()?;
        self.created.insert(reference.id(), annotation);
        Ok(reference)
    }

    /// Lists the new annotation `annotation`, created as `reference`, on its page.
    ///
    /// # Errors
    /// Fails when the document had no such page.
    pub(crate) fn append(
        &mut self,
        annotation: &Annotation,
        reference: ObjectRef<AnnotationObject>,
    ) -> WriteResult<()> {
        self.located.insert(annotation.id, reference.id());
        self.list(annotation)?.append(reference);
        Ok(())
    }

    /// Lists `separated` in the place of the object that was both the field `id` and its
    /// widget.
    ///
    /// # Errors
    /// Fails as [`Self::locate_field`] does.
    pub(crate) fn separate_widget(&mut self, id: FieldId, separated: ObjectId) -> WriteResult<()> {
        let Some(field) = self.locate_field(id)? else {
            return Ok(());
        };
        for widget in self.edits.before.widgets(id) {
            if self.locate(widget)? == Some(field) {
                self.list(widget)?.replace(field, separated);
                self.located.insert(widget.id, separated);
            }
        }
        Ok(())
    }

    /// Makes the annotation `parent` refer to `popup`, or to none.
    ///
    /// # Errors
    /// Fails when the annotation cannot be read.
    pub(crate) fn link_popup(
        &mut self,
        parent: Option<ObjectId>,
        popup: Option<ObjectRef<AnnotationObject>>,
    ) -> WriteResult<()> {
        let Some(parent) = parent else {
            return Ok(());
        };
        if let Some(parent) = self.created.get_mut(&parent) {
            parent.popup = popup;
            return Ok(());
        }
        let mut changes = EntryChanges::default();
        changes.put(
            b"Popup",
            popup.map(|popup| ObjectVariant::Reference(popup.id())),
        );
        self.change(parent, changes)
    }

    /// Makes `changes` in the dictionary `object`.
    ///
    /// # Errors
    /// Fails when it cannot be read.
    pub(crate) fn change(&mut self, object: ObjectId, changes: EntryChanges) -> WriteResult<()> {
        if changes.is_empty() {
            return Ok(());
        }
        self.document
            .edit_dictionary(object, |entries| changes.apply(entries))
    }

    /// Writes the new annotations and the changed lists.
    ///
    /// # Errors
    /// Fails when an annotation cannot be written or a page cannot be read.
    pub(crate) fn write(self) -> WriteResult<()> {
        for (object, annotation) in &self.created {
            self.document.assets.objects.define(*object, annotation)?;
        }
        for list in self.lists.into_values() {
            list.write(self.document)?;
        }
        Ok(())
    }
}
