//! The tree that lists a document's pages.

use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    dictionary_encoder::DictionaryEncoder, object_ref::ObjectRef, object_store::ObjectStore,
    object_write_error::ObjectWriteResult, page::Page, to_pdf_object::ToPdfObject,
};

/// The pages of a document, in order.
#[derive(Debug, Clone, Default)]
pub(crate) struct PageTree {
    /// The pages.
    pub(crate) pages: Vec<ObjectRef<Page>>,
}

impl ToPdfObject for PageTree {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"Pages");
        dictionary.entry(b"Kids", self.pages.as_slice())?;
        dictionary.entry(b"Count", &i64::try_from(self.pages.len())?)?;
        Ok(dictionary.finish())
    }
}
