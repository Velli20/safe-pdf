//! Actions of links, buttons and bookmarks.

use pdf_annotation_core::pdf_data::AnnotationAction;
use pdf_object_reader::object_variant::ObjectVariant;

use crate::{error::WriteResult, object_store::ObjectStore, to_pdf_object::ToPdfObject};

impl ToPdfObject for AnnotationAction {
    #[expect(unused_variables, reason = "not implemented yet")]
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write the action dictionary")
    }
}
