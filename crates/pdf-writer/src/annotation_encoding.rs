//! Annotations.

use pdf_annotation_core::{metadata::AnnotationMetadata, models::AnnotationContent};
use pdf_object_reader::{dictionary::Dictionary, object_variant::ObjectVariant};

use crate::{
    encode::ToPdfObject, error::WriteResult, form_field_encoding::FieldObject,
    form_xobject::FormXObject, object_ref::ObjectRef, object_store::ObjectStore, page::Page,
};

/// An annotation with the objects it is connected to.
#[derive(Debug, Clone)]
pub struct AnnotationObject {
    /// The page the annotation is on.
    pub page: ObjectRef<Page>,
    /// The annotation's flags and action.
    pub metadata: AnnotationMetadata,
    /// What the annotation is and shows.
    pub content: AnnotationContent,
    /// The appearance viewers draw.
    pub appearance: Option<ObjectRef<FormXObject>>,
    /// The field a widget displays.
    pub field: Option<ObjectRef<FieldObject>>,
    /// The original dictionary of an edited annotation. Entries that `content` does not
    /// represent are carried over from it.
    pub source: Option<Dictionary>,
}

impl ToPdfObject for AnnotationObject {
    #[expect(unused_variables, reason = "not implemented yet")]
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write the common entries and those of the annotation's kind over the source")
    }
}
