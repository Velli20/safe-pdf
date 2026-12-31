//! Removal of annotations from an existing document.

use pdf_annotation_core::{kind::AnnotationKind, models::Annotation};
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
};

use crate::{
    annotation_store::AnnotationStore, edited_annotations::EditedAnnotations, error::WriteResult,
};

/// Removes the deleted annotations.
pub(crate) struct AnnotationRemover<'a, 'document> {
    /// The annotations before and after they were edited.
    pub(crate) edits: &'a EditedAnnotations<'a>,
    /// The objects of the annotations.
    pub(crate) annotations: &'a mut AnnotationStore<'document>,
}

impl AnnotationRemover<'_, '_> {
    /// Removes the annotations, popups first, since others refer to them.
    ///
    /// # Errors
    /// Fails when an annotation cannot be read.
    pub(crate) fn remove_all(mut self) -> WriteResult<()> {
        let (popups, others): (Vec<_>, Vec<_>) =
            self.edits.removed_annotations().partition(|annotation| {
                matches!(annotation.content.payload, AnnotationKind::Popup { .. })
            });
        for popup in popups {
            let parent = popup.content.payload.popup_parent();
            let parent = self.annotations.locate_parent(parent)?;
            self.annotations.link_popup(parent, None)?;
            self.remove(popup)?;
        }
        for annotation in others {
            self.remove_unread_popup(annotation)?;
            self.remove(annotation)?;
        }
        Ok(())
    }

    /// Removes `annotation`.
    fn remove(&mut self, annotation: &Annotation) -> WriteResult<()> {
        let Some(object) = self.annotations.locate(annotation)? else {
            return Ok(());
        };
        let bound_field = annotation.content.payload.bound_field();
        let field = match bound_field {
            Some(field) => self.annotations.field(field)?,
            None => None,
        };
        self.annotations.list(annotation)?.remove(object);
        // Several pages may list the same object.
        if self.edits.keeps_object(object) {
            return Ok(());
        }
        self.annotations.note_removal(object)?;
        if let Some(field) = field {
            return field.remove_widget(object, self.annotations.document);
        }
        // The object may hold a deleted field as well, whose place in the form is needed to
        // remove it.
        if let Some(field) = bound_field
            && self.annotations.locate_field(field)? == Some(object)
        {
            return Ok(());
        }
        self.discard(object);
        Ok(())
    }

    /// Removes the popup of the deleted annotation `parent`, if the document has one that
    /// could not be read as an annotation.
    fn remove_unread_popup(&mut self, parent: &Annotation) -> WriteResult<()> {
        let Some(object) = self.annotations.locate(parent)? else {
            return Ok(());
        };
        let reader = self.annotations.document.reader();
        let entries: Dictionary = reader.read_indirect(object)?;
        let Some(popup) = entries.reference(b"Popup") else {
            return Ok(());
        };
        if self.edits.keeps_object(popup) {
            return Ok(());
        }
        drop(reader);
        self.annotations.list(parent)?.remove(popup);
        self.discard(popup);
        Ok(())
    }

    /// Replaces the object of a removed annotation by nothing.
    fn discard(&mut self, object: ObjectId) {
        let objects = &mut self.annotations.document.assets.objects;
        objects.replace(object, ObjectVariant::Null);
    }
}
