//! Name trees, which map names to objects.

use std::{collections::BTreeMap, sync::Arc};

use pdf_object_reader::{ObjectReader, object_variant::ObjectVariant};

use crate::{
    edited_objects::EditedObjects,
    object_ref::ObjectRef,
    object_store::ObjectStore,
    object_write_error::ObjectWriteResult,
    search_tree::{KeyedValue, SearchKey, SearchTree, SearchTreeReader},
    to_pdf_object::{ByteString, ToPdfObject},
};

/// Objects by name, in the byte order a name tree requires.
#[derive(Debug, Clone)]
pub(crate) struct NameTree<T> {
    /// The named objects.
    pub(crate) entries: BTreeMap<Vec<u8>, ObjectRef<T>>,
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
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl<T> NameTree<T> {
    /// Reads the tree with the root `root`. What is damaged is left out.
    pub(crate) fn read(
        root: Option<&ObjectVariant>,
        reader: &ObjectReader<EditedObjects<'_>>,
    ) -> Self {
        let mut tree = Self::default();
        for pair in SearchTreeReader::new(reader).read(root) {
            let name = reader.read::<Arc<[u8]>>(&pair.key);
            if let (Ok(name), ObjectVariant::Reference(object)) = (name, pair.value) {
                tree.entries
                    .insert(name.to_vec(), ObjectRef::from_id(object));
            }
        }
        tree
    }
}

impl SearchKey for ByteString<'_> {
    const PAIRS_ENTRY: &'static [u8] = b"Names";
}

impl<T> ToPdfObject for NameTree<T> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let values = self
            .entries
            .iter()
            .map(|(name, object)| KeyedValue {
                key: ByteString(name),
                value: ObjectVariant::Reference(object.id()),
            })
            .collect();
        SearchTree { values }.to_pdf_object(objects)
    }
}
