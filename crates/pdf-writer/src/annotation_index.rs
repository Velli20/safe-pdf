//! Lookup of annotations and fields by identity.

use std::collections::{BTreeMap, HashMap};

use pdf_annotation_core::{
    fields::{Field, FieldId},
    models::{Annotation, AnnotationId, DocumentData},
};

/// The annotations and fields of a document in one state, by identity.
pub(crate) struct AnnotationIndex<'a> {
    /// The annotations and fields.
    pub(crate) data: &'a DocumentData,
    /// The annotations.
    annotations: HashMap<AnnotationId, &'a Annotation>,
    /// The fields.
    fields: BTreeMap<FieldId, &'a Field>,
    /// The widgets that display each field.
    widgets: BTreeMap<FieldId, Vec<&'a Annotation>>,
}

impl<'a> AnnotationIndex<'a> {
    /// Indexes `data`.
    pub(crate) fn new(data: &'a DocumentData) -> Self {
        let mut widgets: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for annotation in &data.annotations {
            if let Some(field) = annotation.content.payload.bound_field() {
                widgets.entry(field).or_default().push(annotation);
            }
        }
        let annotations = data.annotations.iter();
        let fields = data.fields.iter();
        Self {
            data,
            annotations: annotations
                .map(|annotation| (annotation.id, annotation))
                .collect(),
            fields: fields.map(|field| (field.id, field)).collect(),
            widgets,
        }
    }

    /// The annotation `id`, if there is one.
    pub(crate) fn annotation(&self, id: AnnotationId) -> Option<&'a Annotation> {
        self.annotations.get(&id).copied()
    }

    /// The field `id`, if there is one.
    pub(crate) fn field(&self, id: FieldId) -> Option<&'a Field> {
        self.fields.get(&id).copied()
    }

    /// The widgets that display the field `id`.
    pub(crate) fn widgets(&self, id: FieldId) -> &[&'a Annotation] {
        self.widgets.get(&id).map_or(&[], Vec::as_slice)
    }
}
