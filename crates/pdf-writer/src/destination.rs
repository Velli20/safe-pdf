//! Named places in the document.

use pdf_annotation_core::pdf_data::ExplicitDestination;
use pdf_object_reader::object_variant::ObjectVariant;
use pdf_object_writer::{ObjectStore, ObjectWriteResult, ToPdfObject};

/// A destination that links refer to by name, so they need not know its page yet.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NamedDestination(pub ExplicitDestination);

impl ToPdfObject for NamedDestination {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        self.0.to_pdf_object(objects)
    }
}
