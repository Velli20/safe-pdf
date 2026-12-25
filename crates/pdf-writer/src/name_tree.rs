//! Name trees, which map names to objects.

use std::collections::BTreeMap;

use pdf_object_reader::{object_id::ObjectId, object_variant::ObjectVariant};

use crate::{
    dictionary_encoder::DictionaryEncoder,
    error::WriteResult,
    object_ref::ObjectRef,
    object_store::ObjectStore,
    to_pdf_object::{ByteString, ToPdfObject},
};

/// The most names or kids of one node, so that a viewer looking up a name reads little.
const NODE_CAPACITY: usize = 64;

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

/// An object with its name.
struct NamedObject<'a> {
    /// The name.
    name: &'a [u8],
    /// The object.
    object: ObjectVariant,
}

/// The least and greatest name at or below a node.
#[derive(Clone, Copy)]
struct NameLimits<'a> {
    /// The least name.
    least: &'a [u8],
    /// The greatest name.
    greatest: &'a [u8],
}

/// What a node of the tree lists.
enum NodeContent<'level, 'a> {
    /// Named objects.
    Names(&'level [NamedObject<'a>]),
    /// Nodes with names greater than those of the ones before.
    Kids(&'level [StoredNode<'a>]),
}

/// A node written as an object of its own.
struct StoredNode<'a> {
    /// The object.
    object: ObjectId,
    /// The names it covers.
    limits: NameLimits<'a>,
}

/// A node of the tree.
struct TreeNode<'level, 'a> {
    /// The names covered; the root does not state them.
    limits: Option<NameLimits<'a>>,
    /// What the node lists.
    content: NodeContent<'level, 'a>,
}

impl<'a> NodeContent<'_, 'a> {
    /// The names covered, or `None` when there are none.
    fn limits(&self) -> Option<NameLimits<'a>> {
        match self {
            Self::Names(names) => Some(NameLimits {
                least: names.first()?.name,
                greatest: names.last()?.name,
            }),
            Self::Kids(kids) => Some(NameLimits {
                least: kids.first()?.limits.least,
                greatest: kids.last()?.limits.greatest,
            }),
        }
    }

    /// Writes the content as a node below the root.
    fn store(self, objects: &mut ObjectStore) -> WriteResult<Option<StoredNode<'a>>> {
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

impl ToPdfObject for TreeNode<'_, '_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        if let Some(NameLimits { least, greatest }) = self.limits {
            let limits = [least, greatest].map(ByteString);
            dictionary.entry(b"Limits", limits.as_slice())?;
        }
        match self.content {
            NodeContent::Names(names) => dictionary.entry(b"Names", &NamePairs(names))?,
            NodeContent::Kids(kids) => {
                let kids = kids.iter().map(|kid| ObjectVariant::Reference(kid.object));
                dictionary.object(b"Kids", ObjectVariant::Array(kids.collect()));
            }
        }
        Ok(dictionary.finish())
    }
}

/// Named objects as one array, each name followed by its object.
struct NamePairs<'level, 'a>(&'level [NamedObject<'a>]);

impl ToPdfObject for NamePairs<'_, '_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let mut array = Vec::new();
        for named in self.0 {
            array.push(ByteString(named.name).to_pdf_object(objects)?);
            array.push(named.object.clone());
        }
        Ok(ObjectVariant::Array(array.into()))
    }
}

impl<T> ToPdfObject for NameTree<T> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let names: Vec<_> = self
            .entries
            .iter()
            .map(|(name, object)| NamedObject {
                name,
                object: ObjectVariant::Reference(object.id()),
            })
            .collect();
        if names.len() <= NODE_CAPACITY {
            let content = NodeContent::Names(&names);
            return TreeNode {
                limits: None,
                content,
            }
            .to_pdf_object(objects);
        }

        let mut level = Vec::new();
        for names in names.chunks(NODE_CAPACITY) {
            level.extend(NodeContent::Names(names).store(objects)?);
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
