//! The parent tree, which leads from content and annotations to their structure elements.

use std::collections::BTreeMap;

use num_traits::ToPrimitive;
use pdf_object_reader::{object_id::ObjectId, object_variant::ObjectVariant};

use crate::{
    error::{WriteError, WriteResult},
    object_store::ObjectStore,
    search_tree::{KeyedValue, SearchKey, SearchTree},
    structure_tree::{StructureContent, StructureTree},
    to_pdf_object::ToPdfObject,
};

impl SearchKey for i64 {
    const PAIRS_ENTRY: &'static [u8] = b"Nums";
}

/// The structure elements that pages and annotations belong to, by the key each states.
#[derive(Debug, Default)]
pub(crate) struct ParentTree {
    /// For a page, the elements of its marked content, indexed by marked-content identifier.
    /// For an annotation, a reference to its element.
    pub(crate) entries: BTreeMap<i64, ObjectVariant>,
    /// The least key that has never been used.
    pub(crate) next_key: i64,
}

impl ParentTree {
    /// Adds a page or annotation with the value `value` and returns its key.
    ///
    /// # Errors
    /// Fails when no keys are left.
    pub(crate) fn add(&mut self, value: ObjectVariant) -> WriteResult<i64> {
        let key = self.next_key;
        self.next_key = key.checked_add(1).ok_or(WriteError::TooManyObjects)?;
        self.entries.insert(key, value);
        Ok(key)
    }
}

/// The elements of pages are written as objects of their own, so that a node stays small.
impl ToPdfObject for ParentTree {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let mut values = Vec::with_capacity(self.entries.len());
        for (key, value) in &self.entries {
            let value = match value {
                ObjectVariant::Array(_) => {
                    let object = objects.allocate()?;
                    objects.replace(object, value.clone());
                    ObjectVariant::Reference(object)
                }
                _ => value.clone(),
            };
            values.push(KeyedValue { key: *key, value });
        }
        SearchTree { values }.to_pdf_object(objects)
    }
}

/// The elements of the marked content of one page, by marked-content identifier.
#[derive(Debug, Default)]
pub(crate) struct PageParents {
    /// The objects of the elements.
    elements: BTreeMap<u32, ObjectId>,
}

impl PageParents {
    /// Adds the elements to `known`, those the page has already.
    pub(crate) fn added_to(&self, known: Vec<ObjectVariant>) -> ObjectVariant {
        let mut array = known;
        for (identifier, element) in &self.elements {
            let index = identifier.to_usize().unwrap_or(usize::MAX);
            if array.len() <= index {
                array.resize(index.saturating_add(1), ObjectVariant::Null);
            }
            if let Some(entry) = array.get_mut(index) {
                *entry = ObjectVariant::Reference(*element);
            }
        }
        ObjectVariant::Array(array.into())
    }
}

/// The pages and annotations that belong to structure elements.
#[derive(Debug, Default)]
pub(crate) struct StructureParents {
    /// The pages with marked content.
    pub(crate) pages: BTreeMap<ObjectId, PageParents>,
    /// The objects of the elements of annotations.
    pub(crate) annotations: BTreeMap<ObjectId, ObjectId>,
}

impl StructureParents {
    /// Collects the content of the elements of `tree`, which are written as `elements`.
    pub(crate) fn new(tree: &StructureTree, elements: &[ObjectId]) -> Self {
        let mut parents = Self::default();
        for (element, object) in tree.elements().iter().zip(elements) {
            for content in element.content() {
                match content {
                    StructureContent::Marked(marked) => {
                        let page = parents.pages.entry(marked.page.id()).or_default();
                        page.elements.insert(marked.identifier, *object);
                    }
                    StructureContent::Annotation { annotation, .. } => {
                        parents.annotations.insert(annotation.id(), *object);
                    }
                    StructureContent::Element(_) => {}
                }
            }
        }
        parents
    }
}
