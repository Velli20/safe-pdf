//! The tree that lists a document's pages.

use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    encode::ToPdfObject, error::WriteResult, object_ref::ObjectRef, object_store::ObjectStore,
    page::Page,
};

/// The pages of a document, in order.
#[derive(Debug, Clone, Default)]
pub struct PageTree {
    /// The pages.
    pub pages: Vec<ObjectRef<Page>>,
}

impl ToPdfObject for PageTree {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write /Kids and /Count")
    }
}
