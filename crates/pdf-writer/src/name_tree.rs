//! Name trees, which map names to objects.

use std::collections::BTreeMap;

use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    error::WriteResult, object_ref::ObjectRef, object_store::ObjectStore,
    to_pdf_object::ToPdfObject,
};

/// Objects by name, in the byte order a name tree requires.
#[derive(Debug, Clone)]
pub struct NameTree<T> {
    /// The named objects.
    pub entries: BTreeMap<Vec<u8>, ObjectRef<T>>,
}

impl<T> Default for NameTree<T> {
    fn default() -> Self {
        Self {
            entries: BTreeMap::new(),
        }
    }
}

impl<T> NameTree<T> {
    /// Whether nothing is named.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl<T> ToPdfObject for NameTree<T> {
    #[expect(unused_variables, reason = "not implemented yet")]
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write leaves with /Limits below intermediate nodes")
    }
}
