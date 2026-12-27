//! Encoding of changes to the visibility of layers.

use pdf_object_reader::{object_id::ObjectId, object_variant::ObjectVariant};
use pdf_object_writer::{ObjectStore, ObjectWriteResult, ToPdfObject};

use crate::{OcgOperation, OcgState, OcgTarget, error::OptionalContentError};

/// Each operation is followed by the groups it applies to.
impl ToPdfObject for OcgState {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut array = Vec::new();
        for change in &self.changes {
            array.push(ObjectVariant::name_from_bytes(match change.operation {
                OcgOperation::On => b"ON",
                OcgOperation::Off => b"OFF",
                OcgOperation::Toggle => b"Toggle",
            }));
            for group in &change.groups {
                let OcgTarget::Reference { number, generation } = group else {
                    return Err(OptionalContentError::UnidentifiedGroup.into());
                };
                array.push(ObjectVariant::Reference(ObjectId::new(
                    *number,
                    *generation,
                )));
            }
        }
        Ok(ObjectVariant::Array(array.into()))
    }
}
