//! The parent tree, which leads from content and annotations to their structure elements.

use std::collections::BTreeMap;

use num_traits::ToPrimitive;
use pdf_document_edit::{
    edited_objects::EditedObjects,
    search_tree::{KeyedValue, SearchTree},
};
use pdf_object_reader::search_tree_reader::SearchTreeReader;
use pdf_object_reader::{
    ObjectReader, dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_array::PdfArray,
};
use pdf_object_writer::{ObjectStore, ObjectWriteError, ObjectWriteResult, ToPdfObject};
use pdf_structure::{StructureContent, StructureTree};

use crate::error::{WriteError, WriteResult};

/// The structure elements that pages and annotations belong to, by the key each states.
#[derive(Debug, Default)]
pub(crate) struct ParentTree {
    /// For a page, the elements of its marked content, indexed by marked-content identifier.
    /// For an annotation, a reference to its element.
    entries: BTreeMap<i64, ObjectVariant>,
    /// The least key that has never been used.
    pub(crate) next_key: i64,
    /// The keys of pages that have elements already, whose entries are arrays.
    page_keys: BTreeMap<ObjectId, i64>,
    /// The keys of annotations that have an element already.
    annotation_keys: BTreeMap<ObjectId, i64>,
}

impl ParentTree {
    /// Reads the parent tree of the structure root `root`, with the elements of
    /// `tagged`, which are pages, forms and annotations. What is damaged is left out.
    pub(crate) fn read(
        root: &Dictionary,
        tagged: impl Iterator<Item = ObjectId>,
        reader: &ObjectReader<EditedObjects<'_>>,
    ) -> Self {
        let mut tree = Self::default();
        for pair in SearchTreeReader::new(reader).read(root.get(b"ParentTree")) {
            if let Ok(key) = reader.read::<i64>(&pair.key) {
                tree.entries.insert(key, pair.value);
            }
        }
        let declared: Option<i64> = reader.lenient(root, b"ParentTreeNextKey");
        let unused = tree
            .entries
            .last_key_value()
            .map_or(0, |(greatest, _)| greatest.saturating_add(1));
        tree.next_key = declared.unwrap_or_default().max(unused).max(0);
        for object in tagged {
            tree.read_tagged(object, reader);
        }
        tree
    }

    /// Reads the elements of `object`, if it has a key.
    fn read_tagged(&mut self, object: ObjectId, reader: &ObjectReader<EditedObjects<'_>>) {
        let entries: Dictionary = match reader.source().get(object.number) {
            Some(ObjectVariant::Stream(stream)) => stream.dictionary.clone(),
            _ => reader.read_indirect(object).unwrap_or_default(),
        };
        let own: Option<i64> = reader.lenient(&entries, b"StructParent");
        if let Some(key) = own.filter(|key| self.annotation_element(*key).is_some()) {
            self.annotation_keys.insert(object, key);
        }
        let Some(key) = reader.lenient(&entries, b"StructParents") else {
            return;
        };
        let Some(entry) = self.entries.get_mut(&key) else {
            return;
        };
        *entry = ObjectVariant::Array(reader.read(entry).unwrap_or_default());
        self.page_keys.insert(object, key);
    }

    /// Whether `object`, one of those the tree was read with, has a key in it.
    pub(crate) fn knows(&self, object: ObjectId) -> bool {
        self.page_keys.contains_key(&object) || self.annotation_keys.contains_key(&object)
    }

    /// Keeps the entries for which `keep` returns `true`.
    pub(crate) fn retain(&mut self, keep: impl Fn(&ObjectVariant) -> bool) {
        self.entries.retain(|_, parents| keep(parents));
    }

    /// The element of the annotation with the key `key`, if it has one.
    pub(crate) fn annotation_element(&self, key: i64) -> Option<ObjectId> {
        match self.entries.get(&key)? {
            ObjectVariant::Reference(element) => Some(*element),
            _ => None,
        }
    }

    /// Adds the pages and annotations in `parents`, and gives a key to those without one.
    ///
    /// # Errors
    /// Fails when no keys are left, or a page or annotation was not written.
    pub(crate) fn extend(
        &mut self,
        parents: &StructureParents,
        objects: &mut ObjectStore,
    ) -> WriteResult<()> {
        for (page, parents) in &parents.pages {
            let known = self.page_keys.get(page);
            let known = known.and_then(|key| self.entries.get_mut(key));
            if let Some(ObjectVariant::Array(elements)) = known {
                *elements = parents.added_to(elements.as_slice().to_vec());
                continue;
            }
            let elements = parents.added_to(Vec::new());
            let key = self.add(ObjectVariant::Array(elements))?;
            objects
                .insert_entry(*page, b"StructParents", ObjectVariant::Integer(key))
                .map_err(|_| WriteError::UnknownTaggedObject(*page))?;
        }
        for (annotation, element) in &parents.annotations {
            if let Some(key) = self.annotation_keys.get(annotation) {
                self.entries
                    .insert(*key, ObjectVariant::Reference(*element));
                continue;
            }
            let key = self.add(ObjectVariant::Reference(*element))?;
            objects
                .insert_entry(*annotation, b"StructParent", ObjectVariant::Integer(key))
                .map_err(|_| WriteError::UnknownTaggedObject(*annotation))?;
        }
        Ok(())
    }

    /// Adds a page or annotation with the value `value` and returns its key.
    ///
    /// # Errors
    /// Fails when no keys are left.
    fn add(&mut self, value: ObjectVariant) -> WriteResult<i64> {
        let key = self.next_key;
        self.next_key = key.checked_add(1).ok_or(ObjectWriteError::TooManyObjects)?;
        self.entries.insert(key, value);
        Ok(key)
    }
}

/// The elements of pages are written as objects of their own, so that a node stays small.
impl ToPdfObject for ParentTree {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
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
struct PageParents {
    /// The objects of the elements.
    elements: BTreeMap<u32, ObjectId>,
}

impl PageParents {
    /// Adds the elements to `known`, those the page has already.
    fn added_to(&self, known: Vec<ObjectVariant>) -> PdfArray {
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
        array.into()
    }
}

/// The pages and annotations that belong to structure elements.
#[derive(Debug)]
pub(crate) struct StructureParents {
    /// The pages with marked content.
    pages: BTreeMap<ObjectId, PageParents>,
    /// The objects of the elements of annotations.
    annotations: BTreeMap<ObjectId, ObjectId>,
}

/// Content with the element it belongs to.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TaggedOwner {
    /// The content, which is not an element.
    pub(crate) content: StructureContent,
    /// The object of the element.
    pub(crate) element: ObjectId,
}

impl TaggedOwner {
    /// The object that states the key of the content in the parent tree.
    pub(crate) fn container(&self) -> ObjectId {
        match self.content {
            StructureContent::Marked(marked) => marked.container(),
            StructureContent::Annotation { annotation, .. } => annotation,
            StructureContent::ExternalObject { object, .. } => object,
            StructureContent::Element(_) => self.element,
        }
    }
}

impl StructureParents {
    /// Collects the content of the elements of `tree`, which are written as `elements`.
    pub(crate) fn new(tree: &StructureTree, elements: &[ObjectId]) -> Self {
        let mut owners = Vec::new();
        for (element, object) in tree.elements().iter().zip(elements) {
            let content = element.content().iter();
            let content = content.filter(|content| content.element().is_none());
            owners.extend(content.map(|content| TaggedOwner {
                content: *content,
                element: *object,
            }));
        }
        Self::collect(&owners)
    }

    /// Collects the pages and annotations in `owners`.
    pub(crate) fn collect(owners: &[TaggedOwner]) -> Self {
        let mut parents = Self {
            pages: BTreeMap::new(),
            annotations: BTreeMap::new(),
        };
        for owner in owners {
            match owner.content {
                StructureContent::Marked(marked) => {
                    let page = parents.pages.entry(marked.container()).or_default();
                    page.elements.insert(marked.identifier, owner.element);
                }
                StructureContent::Annotation { .. } | StructureContent::ExternalObject { .. } => {
                    parents.annotations.insert(owner.container(), owner.element);
                }
                StructureContent::Element(_) => {}
            }
        }
        parents
    }
}
