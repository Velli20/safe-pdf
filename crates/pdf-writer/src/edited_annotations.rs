//! The difference between the annotations a document was read with and their edited state.

use std::collections::BTreeSet;

use pdf_annotation_core::{
    SourceAnnotation,
    fields::{Field, FieldId, NewField},
    models::{Annotation, AnnotationId, DocumentData},
};
use pdf_object_reader::object_id::ObjectId;

use crate::{
    annotation_baseline::AnnotationBaseline,
    annotation_index::AnnotationIndex,
    error::{WriteError, WriteResult},
};

/// The annotations and fields of a document, before and after they were edited.
pub(crate) struct EditedAnnotations<'a> {
    /// The annotations as they were read.
    baseline: &'a AnnotationBaseline,
    /// The annotations and fields as they were read.
    pub(crate) before: AnnotationIndex<'a>,
    /// The annotations and fields now.
    pub(crate) after: AnnotationIndex<'a>,
    /// The numbers of the objects that annotations which still exist were read from.
    kept_objects: BTreeSet<u32>,
}

impl<'a> EditedAnnotations<'a> {
    /// Compares `edited` with `baseline`.
    ///
    /// # Errors
    /// Fails when `edited` did not start out as `baseline`: what it lacks would be taken for
    /// deleted.
    pub(crate) fn new(
        baseline: &'a AnnotationBaseline,
        edited: &'a DocumentData,
    ) -> WriteResult<Self> {
        let before = AnnotationIndex::new(baseline.data());
        let after = AnnotationIndex::new(edited);
        let kept_objects = before
            .data
            .annotations
            .iter()
            .filter(|annotation| after.annotation(annotation.id).is_some())
            .filter_map(|annotation| annotation.source()?.object_number)
            .collect();
        let edits = Self {
            baseline,
            before,
            after,
            kept_objects,
        };
        if edits.have_common_origin() {
            Ok(edits)
        } else {
            Err(WriteError::ForeignSnapshot)
        }
    }

    /// Whether the edited state started out as the annotations that were read.
    fn have_common_origin(&self) -> bool {
        let (original, edited) = (self.before.data, self.after.data);
        if edited.document.page_count != original.document.page_count
            || edited.next_annotation_id < original.next_annotation_id
            || edited.next_field_id < original.next_field_id
        {
            return false;
        }
        let mut annotations = edited
            .annotations
            .iter()
            .filter(|annotation| annotation.id.0 < original.next_annotation_id);
        let mut fields = edited
            .fields
            .iter()
            .filter(|field| field.id.0 < original.next_field_id);
        annotations.all(|annotation| self.has_original(annotation))
            && fields.all(|field| {
                let object = |field: &Field| {
                    let source = field.definition.metadata.source.as_ref();
                    source.map(|widget| widget.field_id)
                };
                let source = self.before.field(field.id);
                source.is_some_and(|source| object(source) == object(field))
            })
    }

    /// Whether `edited` was read from the object that had its identity.
    fn has_original(&self, edited: &Annotation) -> bool {
        let object_number = |source: &SourceAnnotation| source.object_number;
        self.before.annotation(edited.id).is_some_and(|original| {
            original.page == edited.page
                && original.source().map(object_number) == edited.source().map(object_number)
        })
    }

    /// The position of the annotation `id` among the readable ones of its page, if the
    /// document had it.
    pub(crate) fn source_position(&self, id: AnnotationId) -> Option<usize> {
        self.baseline.position(id)
    }

    /// The annotations that were added.
    pub(crate) fn added_annotations(&self) -> impl Iterator<Item = &'a Annotation> {
        let annotations = self.after.data.annotations.iter();
        annotations.filter(|annotation| self.before.annotation(annotation.id).is_none())
    }

    /// The annotations that were deleted.
    pub(crate) fn removed_annotations(&self) -> impl Iterator<Item = &'a Annotation> {
        let annotations = self.before.data.annotations.iter();
        annotations.filter(|annotation| self.after.annotation(annotation.id).is_none())
    }

    /// Whether an annotation that still exists was read from `object`.
    pub(crate) fn keeps_object(&self, object: ObjectId) -> bool {
        self.kept_objects.contains(&object.number)
    }

    /// Whether the field `id` still exists and is defined in another way or has another value
    /// than before.
    pub(crate) fn has_new_definition(&self, id: FieldId) -> bool {
        self.has_change(id, |before, after| before != after)
    }

    /// Whether the field `id` still exists and shows something else than before.
    pub(crate) fn shows_new_value(&self, id: FieldId) -> bool {
        self.has_change(id, |before, after| {
            before.content != after.content || before.behavior.format != after.behavior.format
        })
    }

    /// Whether `is_change` finds a change in the field `id`, which none is when it was added or
    /// deleted.
    fn has_change(&self, id: FieldId, is_change: impl Fn(&NewField, &NewField) -> bool) -> bool {
        let (Some(before), Some(after)) = (self.before.field(id), self.after.field(id)) else {
            return false;
        };
        is_change(&before.definition, &after.definition)
    }
}
