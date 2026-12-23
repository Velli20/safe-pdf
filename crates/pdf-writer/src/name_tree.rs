//! Name trees, which map names to objects.

use std::collections::BTreeMap;

use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    encode::ToPdfObject, error::WriteResult, object_ref::ObjectRef, object_store::ObjectStore,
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

impl<T> ToPdfObject for NameTree<T> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write leaves with /Limits below intermediate nodes")
    }
}
