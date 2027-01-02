//! The root of a structure tree.

use pdf_document_edit::{edited_objects::EditedObjects, name_tree::NameTree};
use pdf_object_reader::{
    ObjectAccess, ObjectReader, dictionary::Dictionary, object_id::ObjectId,
    object_kind::ObjectKind, object_variant::ObjectVariant, pdf_array::PdfArray,
};
use pdf_object_writer::{
    ByteString, DictionaryEncoder, ObjectRef, ObjectStore, ObjectWriteResult, PdfVersion,
    ToPdfObject,
};
use pdf_structure::{StructureElement, StructureTree};

use crate::{
    error::WriteResult,
    parent_tree::{ParentTree, StructureParents},
    role_map::RoleMap,
    structure_writer::StructureWriter,
};

/// The namespace of the structure types PDF 2.0 defines.
const PDF_2_0_NAMESPACE: &[u8] = b"http://iso.org/pdf2/ssn";

/// The root of a structure tree or an element, with its entries.
#[derive(Debug)]
pub(crate) struct StructureNode {
    /// The object.
    pub(crate) object: ObjectId,
    /// The entries.
    pub(crate) entries: Dictionary,
}

impl StructureNode {
    /// The elements and other content listed in `/K`. What is damaged is left out.
    pub(crate) fn kids(&self, reader: &ObjectReader<EditedObjects<'_>>) -> Vec<ObjectVariant> {
        let Some(entry) = self.entries.get(b"K") else {
            return Vec::new();
        };
        let resolved = reader.session().resolve(entry);
        match resolved.map(|resolved| resolved.kind()) {
            Ok(ObjectKind::Array) => reader
                .read::<PdfArray>(entry)
                .map(|kids| kids.into_iter().collect())
                .unwrap_or_default(),
            Ok(ObjectKind::Null) | Err(_) => Vec::new(),
            Ok(_) => vec![entry.clone()],
        }
    }
}

/// The root of a structure tree, to which elements are added.
#[derive(Debug)]
pub(crate) struct StructureRoot {
    /// The root itself.
    pub(crate) node: StructureNode,
    /// The element for the whole document, which holds all others. Without one, they are
    /// directly below the root.
    pub(crate) document: Option<StructureNode>,
    /// The elements and other content below `document`, or below the root without one.
    pub(crate) kids: Vec<ObjectVariant>,
    /// The version whose structure types added elements use.
    pub(crate) version: PdfVersion,
    /// The namespace of those types, unless they are the ones of PDF 1.7.
    pub(crate) namespace: Option<ObjectId>,
    /// The types of the document's own.
    pub(crate) roles: RoleMap,
    /// The elements that have an identifier.
    pub(crate) identifiers: NameTree<StructureElement>,
    /// The elements that pages and annotations belong to.
    pub(crate) parents: ParentTree,
}

/// A structure tree whose elements have been written.
pub(crate) struct WrittenStructure {
    /// The root.
    pub(crate) root: ObjectRef<StructureTree>,
    /// The objects of the added elements, indexed by the identity of each.
    pub(crate) elements: Vec<ObjectId>,
}

impl StructureRoot {
    /// Creates the root for the elements of `tree` in a document without any, with an element
    /// for the whole document unless `tree` has one.
    ///
    /// # Errors
    /// Fails when no object numbers are left.
    pub(crate) fn new(
        tree: &StructureTree,
        version: PdfVersion,
        objects: &mut ObjectStore,
    ) -> WriteResult<Self> {
        let object = objects.allocate()?;
        let namespace = match version {
            PdfVersion::V1_7 => None,
            PdfVersion::V2_0 => Some(objects.add(&StandardNamespace)?.id()),
        };
        let document = match tree.document_element() {
            Some(_) => None,
            None => {
                let document = objects.allocate()?;
                let mut element = DictionaryEncoder::new(objects);
                element.name(b"Type", b"StructElem");
                element.name(b"S", b"Document");
                element.entry(b"P", &object)?;
                element.optional(b"NS", namespace)?;
                Some(StructureNode {
                    object: document,
                    entries: element.into_dictionary(),
                })
            }
        };

        let mut root = DictionaryEncoder::new(objects);
        root.name(b"Type", b"StructTreeRoot");
        if let Some(document) = &document {
            root.entry(b"K", [document.object].as_slice())?;
        }
        if let Some(namespace) = namespace {
            root.entry(b"Namespaces", [namespace].as_slice())?;
        }
        Ok(Self {
            node: StructureNode {
                object,
                entries: root.into_dictionary(),
            },
            document,
            kids: Vec::new(),
            version,
            namespace,
            roles: RoleMap::default(),
            identifiers: NameTree::default(),
            parents: ParentTree::default(),
        })
    }

    /// Writes the elements of `tree` after those the document has, and the root with
    /// everything that leads to them. The pages and annotations they refer to have to be in
    /// `objects`, and are given their keys in the parent tree.
    ///
    /// # Errors
    /// Fails when an element is invalid, or refers to something that was not written.
    pub(crate) fn write(
        mut self,
        tree: &StructureTree,
        objects: &mut ObjectStore,
    ) -> WriteResult<WrittenStructure> {
        let parent = self.document.as_ref().unwrap_or(&self.node).object;
        let elements = StructureWriter {
            tree,
            root: &mut self,
        }
        .write(parent, objects)?;
        self.parents
            .extend(&StructureParents::new(tree, &elements), objects)?;

        let added = tree.roots().iter();
        let added = added.filter_map(|element| element.select(&elements));
        self.kids
            .extend(added.map(|element| ObjectVariant::Reference(*element)));
        let root = self.finish(objects)?;
        Ok(WrittenStructure { root, elements })
    }

    /// Writes the root with everything that leads to the elements, which are written already, and
    /// the element for the whole document if there is one.
    ///
    /// # Errors
    /// Fails when no object numbers are left.
    pub(crate) fn finish(
        mut self,
        objects: &mut ObjectStore,
    ) -> WriteResult<ObjectRef<StructureTree>> {
        let holder = self.document.as_mut().unwrap_or(&mut self.node);
        holder
            .entries
            .insert(b"K", ObjectVariant::Array(self.kids.into()));
        if let Some(document) = self.document {
            objects.replace(document.object, ObjectVariant::Dictionary(document.entries));
        }

        let mut root = DictionaryEncoder::extending(self.node.entries, objects);
        root.indirect(b"ParentTree", &self.parents)?;
        root.entry(b"ParentTreeNextKey", &self.parents.next_key)?;
        if !self.roles.entries.is_empty() {
            root.object(b"RoleMap", ObjectVariant::Dictionary(self.roles.entries));
        }
        let identifiers = Some(&self.identifiers).filter(|identifiers| !identifiers.is_empty());
        match identifiers {
            Some(identifiers) => root.indirect(b"IDTree", identifiers)?,
            None => root.replace(b"IDTree", None::<ObjectId>)?,
        }
        let root = root.finish();
        objects.replace(self.node.object, root);
        Ok(ObjectRef::from_id(self.node.object))
    }

    /// Gives `element` an identifier no other element has.
    pub(crate) fn identify(&mut self, element: ObjectRef<StructureElement>) -> Vec<u8> {
        let mut number = u64::from(element.id().number);
        let identifier = loop {
            let identifier = format!("note-{number}").into_bytes();
            if !self.identifiers.entries.contains_key(&identifier) {
                break identifier;
            }
            number = number.saturating_add(1);
        };
        self.identifiers.entries.insert(identifier.clone(), element);
        identifier
    }
}

/// The namespace of the types PDF 2.0 defines, as an object.
struct StandardNamespace;

impl ToPdfObject for StandardNamespace {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"Namespace");
        dictionary.entry(b"NS", &ByteString(PDF_2_0_NAMESPACE))?;
        Ok(dictionary.finish())
    }
}
