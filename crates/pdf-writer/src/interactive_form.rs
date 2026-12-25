//! The document's form.

use std::collections::BTreeMap;

use pdf_annotation_core::fields::FieldId;
use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    encode::ToPdfObject,
    error::WriteResult,
    form_field_encoding::FieldObject,
    object_ref::ObjectRef,
    object_store::ObjectStore,
    signature::{SignatureRequest, SignatureValue},
};

/// The interactive form of a document. A form without fields is not written.
#[derive(Debug, Default)]
pub struct InteractiveFormBuilder {
    /// The fields by identity. Each is written once its widgets are known.
    fields: BTreeMap<FieldId, FieldObject>,
    /// The signature, for which the form declares that it may only be appended to.
    signature: Option<ObjectRef<SignatureValue>>,
}

impl InteractiveFormBuilder {
    /// Whether the form has no fields.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty() && self.signature.is_none()
    }

    /// The field with the identity `id`, for attaching widgets.
    #[expect(dead_code, reason = "not implemented yet")]
    pub fn field_mut(&mut self, id: FieldId) -> Option<&mut FieldObject> {
        self.fields.get_mut(&id)
    }

    /// Adds a signature field and its value, with the signature itself still missing.
    ///
    /// # Errors
    /// Fails when the document has no object numbers left.
    #[expect(unused_variables, reason = "not implemented yet")]
    pub fn add_signature(
        &mut self,
        request: &SignatureRequest<'_>,
        objects: &mut ObjectStore,
    ) -> WriteResult<ObjectRef<SignatureValue>> {
        todo!("add the field and a signature dictionary with room for the signature")
    }
}

impl ToPdfObject for InteractiveFormBuilder {
    #[expect(unused_variables, reason = "not implemented yet")]
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write /Fields, /SigFlags and /DR")
    }
}
