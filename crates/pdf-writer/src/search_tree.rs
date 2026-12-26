//! Trees that let a viewer find a value by its key without reading all of them.

use pdf_object_reader::{object_id::ObjectId, object_variant::ObjectVariant};

use crate::{
    dictionary_encoder::DictionaryEncoder, error::WriteResult, object_store::ObjectStore,
    to_pdf_object::ToPdfObject,
};

/// The most values or kids of one node, so that a viewer looking up a key reads little.
const NODE_CAPACITY: usize = 64;

/// A key of a search tree.
pub(crate) trait SearchKey: Copy + ToPdfObject {
    /// The entry of a node that lists keys with their values.
    const PAIRS_ENTRY: &'static [u8];
}

/// A value with its key.
pub(crate) struct KeyedValue<K> {
    /// The key.
    pub(crate) key: K,
    /// The value.
    pub(crate) value: ObjectVariant,
}

/// Values in ascending order of their keys.
pub(crate) struct SearchTree<K> {
    /// The values.
    pub(crate) values: Vec<KeyedValue<K>>,
}

/// The least and greatest key at or below a node.
#[derive(Clone, Copy)]
struct KeyLimits<K> {
    /// The least key.
    least: K,
    /// The greatest key.
    greatest: K,
}

/// What a node of the tree lists.
enum NodeContent<'a, K> {
    /// Values.
    Values(&'a [KeyedValue<K>]),
    /// Nodes with keys greater than those of the ones before.
    Kids(&'a [StoredNode<K>]),
}

/// A node written as an object of its own.
struct StoredNode<K> {
    /// The object.
    object: ObjectId,
    /// The keys it covers.
    limits: KeyLimits<K>,
}

/// A node of the tree.
struct TreeNode<'a, K> {
    /// The keys covered; the root does not state them.
    limits: Option<KeyLimits<K>>,
    /// What the node lists.
    content: NodeContent<'a, K>,
}

impl<K: SearchKey> NodeContent<'_, K> {
    /// The keys covered, or `None` when there are none.
    fn limits(&self) -> Option<KeyLimits<K>> {
        match self {
            Self::Values(values) => Some(KeyLimits {
                least: values.first()?.key,
                greatest: values.last()?.key,
            }),
            Self::Kids(kids) => Some(KeyLimits {
                least: kids.first()?.limits.least,
                greatest: kids.last()?.limits.greatest,
            }),
        }
    }

    /// Writes the content as a node below the root.
    fn store(self, objects: &mut ObjectStore) -> WriteResult<Option<StoredNode<K>>> {
        let Some(limits) = self.limits() else {
            return Ok(None);
        };
        let reference = objects.add(&TreeNode {
            limits: Some(limits),
            content: self,
        })?;
        Ok(Some(StoredNode {
            object: reference.id(),
            limits,
        }))
    }
}

impl<K: SearchKey> ToPdfObject for TreeNode<'_, K> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        if let Some(KeyLimits { least, greatest }) = self.limits {
            dictionary.entry(b"Limits", [least, greatest].as_slice())?;
        }
        match self.content {
            NodeContent::Values(values) => {
                dictionary.entry(K::PAIRS_ENTRY, &KeyValuePairs(values))?;
            }
            NodeContent::Kids(kids) => {
                let kids = kids.iter().map(|kid| ObjectVariant::Reference(kid.object));
                dictionary.object(b"Kids", ObjectVariant::Array(kids.collect()));
            }
        }
        Ok(dictionary.finish())
    }
}

/// Values as one array, each key followed by its value.
struct KeyValuePairs<'a, K>(&'a [KeyedValue<K>]);

impl<K: SearchKey> ToPdfObject for KeyValuePairs<'_, K> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let mut array = Vec::new();
        for keyed in self.0 {
            array.push(keyed.key.to_pdf_object(objects)?);
            array.push(keyed.value.clone());
        }
        Ok(ObjectVariant::Array(array.into()))
    }
}

impl<K: SearchKey> ToPdfObject for SearchTree<K> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        if self.values.len() <= NODE_CAPACITY {
            return TreeNode {
                limits: None,
                content: NodeContent::Values(&self.values),
            }
            .to_pdf_object(objects);
        }

        let mut level = Vec::new();
        for values in self.values.chunks(NODE_CAPACITY) {
            level.extend(NodeContent::Values(values).store(objects)?);
        }
        while level.len() > NODE_CAPACITY {
            let mut above = Vec::new();
            for kids in level.chunks(NODE_CAPACITY) {
                above.extend(NodeContent::Kids(kids).store(objects)?);
            }
            level = above;
        }
        TreeNode {
            limits: None,
            content: NodeContent::Kids(&level),
        }
        .to_pdf_object(objects)
    }
}
