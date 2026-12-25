//! Places in the document that links and bookmarks lead to.
//!
//! Destinations use the model annotations are read into, so a destination taken from one
//! document can be written to another.

use pdf_annotation_core::pdf_data::{
    AnnotationDestination, DestinationTarget, ExplicitDestination,
};
use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    error::WriteResult, object_ref::ObjectRef, object_store::ObjectStore, page::Page,
    to_pdf_object::ToPdfObject,
};

/// A destination that links refer to by name, so they need not know its page yet.
#[derive(Debug, Clone, PartialEq)]
pub struct NamedDestination(pub ExplicitDestination);

impl From<ObjectRef<Page>> for DestinationTarget {
    fn from(page: ObjectRef<Page>) -> Self {
        let id = page.id();
        Self::Reference {
            number: id.number,
            generation: id.generation,
        }
    }
}

impl ToPdfObject for ExplicitDestination {
    #[expect(unused_variables, reason = "not implemented yet")]
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write the destination array")
    }
}

impl ToPdfObject for AnnotationDestination {
    #[expect(unused_variables, reason = "not implemented yet")]
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write the name string or the explicit array")
    }
}

impl ToPdfObject for NamedDestination {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        self.0.to_pdf_object(objects)
    }
}
