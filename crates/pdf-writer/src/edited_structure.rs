//! Changes to the logical structure of an existing document.

use std::sync::Arc;

use pdf_document::document::PdfDocument;
use pdf_object_reader::{
    ObjectAccess, ObjectReader, dictionary::Dictionary, object_id::ObjectId,
    object_kind::ObjectKind, object_variant::ObjectVariant, pdf_array::PdfArray, pdf_name::PdfName,
};

use crate::{
    dictionary_encoder::DictionaryEncoder,
    edited_catalog::EditedCatalog,
    edited_objects::EditedObjects,
    error::WriteResult,
    name_tree::NameTree,
    object_ref::ObjectRef,
    object_store::ObjectStore,
    parent_tree::{PageParents, ParentTree, StructureParents},
    save_options::PdfVersion,
    search_tree::SearchTreeReader,
    structure_tree::{StructureElement, StructureTree},
    structure_writer::{RoleMap, StructureWriter},
};

/// The version whose structure types added elements use. Those of PDF 1.7 are known to every
/// later version.
const ADDED_TYPES: PdfVersion = PdfVersion::V1_7;

/// Adds structure elements to an edited document.
pub(crate) struct EditedStructure<'a> {
    /// The document as it was read.
    document: &'a PdfDocument,
    /// The added elements.
    added: &'a StructureTree,
    /// The added and changed objects.
    objects: &'a mut ObjectStore,
}

impl<'a> EditedStructure<'a> {
    /// Prepares to add the elements of `added` to `document`.
    pub(crate) fn new(
        document: &'a PdfDocument,
        added: &'a StructureTree,
        objects: &'a mut ObjectStore,
    ) -> Self {
        Self {
            document,
            added,
            objects,
        }
    }

    /// Writes the added elements after those the document has.
    ///
    /// A document without any is not declared to be tagged, since what it had before is not.
    ///
    /// # Errors
    /// Fails when an element is invalid or refers to something that is not in the document.
    pub(crate) fn write(mut self) -> WriteResult<()> {
        for object in self.added.tagged_objects() {
            // Collects the object among the changed ones, since it is given a key.
            self.objects
                .edit_dictionary(self.document, object, |_| {})?;
        }
        let mut catalog = EditedCatalog::read(self.document, self.objects)?;
        let existing = self
            .reader()
            .optional::<Dictionary>(&catalog.dictionary, b"StructTreeRoot")
            .ok()
            .flatten();
        let root = match existing {
            Some(dictionary) => {
                let object = match catalog.dictionary.get(b"StructTreeRoot") {
                    Some(ObjectVariant::Reference(id)) => *id,
                    _ => self.objects.allocate()?,
                };
                self.extend(StructureRoot { object, dictionary })?;
                object
            }
            None => StructureWriter::new(self.added, ADDED_TYPES)
                .write(self.objects)?
                .root
                .id(),
        };
        catalog
            .dictionary
            .insert(b"StructTreeRoot", ObjectVariant::Reference(root));
        catalog.write(self.objects);
        Ok(())
    }

    /// Writes the added elements below `root`, with everything that leads to them.
    fn extend(&mut self, root: StructureRoot) -> WriteResult<()> {
        let StructureRoot {
            object,
            mut dictionary,
        } = root;
        let reader = self.reader();
        let mut writer = StructureWriter::new(self.added, ADDED_TYPES);
        writer.roles = RoleMap {
            entries: reader
                .optional(&dictionary, b"RoleMap")
                .ok()
                .flatten()
                .unwrap_or_default(),
        };
        writer.identifiers = reader.read_identifiers(&dictionary);
        let mut parent_tree = reader.read_parent_tree(&dictionary);
        let top_level = reader.read_kids(&dictionary);
        let document_element = match top_level.as_slice() {
            [ObjectVariant::Reference(only)] => reader
                .read_indirect::<Dictionary>(*only)
                .ok()
                .filter(|element| {
                    let role = reader.optional::<PdfName>(element, b"S");
                    role.is_ok_and(|role| role.is_some_and(|role| role.as_bytes() == b"Document"))
                })
                .map(|dictionary| StructureRoot {
                    object: *only,
                    dictionary,
                }),
            _ => None,
        };
        let mut kids = match &document_element {
            Some(element) => reader.read_kids(&element.dictionary),
            None => top_level,
        };
        drop(reader);

        let parent = document_element
            .as_ref()
            .map_or(object, |element| element.object);
        let written = writer.write_elements(parent, None, self.objects)?;
        kids.extend(written.top_level);
        let kids = ObjectVariant::Array(kids.into());
        match document_element {
            Some(mut element) => {
                element.dictionary.insert(b"K", kids);
                let dictionary = ObjectVariant::Dictionary(element.dictionary);
                self.objects.replace(element.object, dictionary);
            }
            None => {
                dictionary.insert(b"K", kids);
            }
        }

        let parents = StructureParents::new(self.added, &written.elements);
        for (page, parents) in &parents.pages {
            self.extend_page(*page, parents, &mut parent_tree)?;
        }
        for (annotation, element) in &parents.annotations {
            let key = parent_tree.add(ObjectVariant::Reference(*element))?;
            let key = ObjectVariant::Integer(key);
            self.objects
                .insert_entry(*annotation, b"StructParent", key)?;
        }

        let mut entries = DictionaryEncoder::new(self.objects);
        entries.indirect(b"ParentTree", &parent_tree)?;
        entries.entry(b"ParentTreeNextKey", &parent_tree.next_key)?;
        if !writer.roles.entries.is_empty() {
            entries.object(b"RoleMap", ObjectVariant::Dictionary(writer.roles.entries));
        }
        if !writer.identifiers.is_empty() {
            entries.indirect(b"IDTree", &writer.identifiers)?;
        }
        for (key, value) in entries.into_dictionary() {
            dictionary.insert(key, value);
        }
        self.objects
            .replace(object, ObjectVariant::Dictionary(dictionary));
        Ok(())
    }

    /// Adds `parents` to the elements that the content of `page` belongs to.
    fn extend_page(
        &mut self,
        page: ObjectId,
        parents: &PageParents,
        parent_tree: &mut ParentTree,
    ) -> WriteResult<()> {
        let reader = self.reader();
        let dictionary: Dictionary = reader.read_indirect(page)?;
        let key: Option<i64> = reader
            .optional(&dictionary, b"StructParents")
            .ok()
            .flatten();
        let known = key.and_then(|key| parent_tree.entries.get_mut(&key));
        if let Some(entry) = known {
            let elements: PdfArray = reader.read(entry).unwrap_or_default();
            *entry = parents.added_to(elements.into_iter().collect());
            return Ok(());
        }
        drop(reader);
        let key = parent_tree.add(parents.added_to(Vec::new()))?;
        let key = ObjectVariant::Integer(key);
        self.objects.insert_entry(page, b"StructParents", key)
    }

    /// A reader of the document's current state.
    fn reader(&self) -> ObjectReader<EditedObjects<'_>> {
        EditedObjects::new(self.document, self.objects).reader()
    }
}

/// The root of a structure tree, or an element.
struct StructureRoot {
    /// The object.
    object: ObjectId,
    /// Its entries.
    dictionary: Dictionary,
}

/// Reads the parts of a structure tree that elements are added to. What is damaged is left
/// out, since viewers cannot read it either.
trait StructureReader {
    /// The elements and other content listed in `/K` of `parent`.
    fn read_kids(&self, parent: &Dictionary) -> Vec<ObjectVariant>;

    /// The elements with an identifier.
    fn read_identifiers(&self, root: &Dictionary) -> NameTree<StructureElement>;

    /// The elements that pages and annotations belong to.
    fn read_parent_tree(&self, root: &Dictionary) -> ParentTree;
}

impl StructureReader for ObjectReader<EditedObjects<'_>> {
    fn read_kids(&self, parent: &Dictionary) -> Vec<ObjectVariant> {
        let Some(entry) = parent.get(b"K") else {
            return Vec::new();
        };
        let kind = self
            .session()
            .resolve(entry)
            .map(|resolved| resolved.kind());
        match kind {
            Ok(ObjectKind::Array) => self
                .read::<PdfArray>(entry)
                .map(|kids| kids.into_iter().collect())
                .unwrap_or_default(),
            Ok(ObjectKind::Null) | Err(_) => Vec::new(),
            Ok(_) => vec![entry.clone()],
        }
    }

    fn read_identifiers(&self, root: &Dictionary) -> NameTree<StructureElement> {
        let mut identifiers = NameTree::default();
        for pair in SearchTreeReader::new(self).read(root.get(b"IDTree")) {
            let name = self.read::<Arc<[u8]>>(&pair.key);
            if let (Ok(name), ObjectVariant::Reference(element)) = (name, pair.value) {
                identifiers
                    .entries
                    .insert(name.to_vec(), ObjectRef::from_id(element));
            }
        }
        identifiers
    }

    fn read_parent_tree(&self, root: &Dictionary) -> ParentTree {
        let mut tree = ParentTree::default();
        for pair in SearchTreeReader::new(self).read(root.get(b"ParentTree")) {
            if let Ok(key) = self.read::<i64>(&pair.key) {
                tree.entries.insert(key, pair.value);
            }
        }
        let declared: Option<i64> = self.optional(root, b"ParentTreeNextKey").ok().flatten();
        let unused = tree
            .entries
            .last_key_value()
            .map_or(0, |(greatest, _)| greatest.saturating_add(1));
        tree.next_key = declared.unwrap_or_default().max(unused).max(0);
        tree
    }
}
