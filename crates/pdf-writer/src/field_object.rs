//! Form fields.

use pdf_annotation_core::fields::NewField;
use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    annotation_object::AnnotationObject, error::WriteResult, object_ref::ObjectRef,
    object_store::ObjectStore, to_pdf_object::ToPdfObject,
};

/// A form field with the widgets that display it.
#[derive(Debug, Clone)]
pub struct FieldObject {
    /// The field's name, value and constraints.
    pub definition: NewField,
    /// The widget annotations displaying the field.
    pub widgets: Vec<ObjectRef<AnnotationObject>>,
}

impl ToPdfObject for FieldObject {
    #[expect(unused_variables, reason = "not implemented yet")]
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write /FT, /Ff, /T, /V, /Opt and /Kids")
    }
}
