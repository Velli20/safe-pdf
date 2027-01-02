//! Changes to the logical structure of an existing document.

use std::iter;

use pdf_document_edit::{edited_objects::EditedObjects, name_tree::NameTree};
use pdf_object_reader::{
    ObjectReader, dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_name::PdfName,
};
use pdf_object_writer::PdfVersion;
use pdf_structure::StructureTree;

use crate::{
    edited_document::EditedDocument,
    error::WriteResult,
    parent_tree::ParentTree,
    role_map::RoleMap,
    structure_root::{StructureNode, StructureRoot},
};

/// The version whose structure types added elements use. Those of PDF 1.7 are known to every
/// later version.
pub(crate) const ADDED_TYPES: PdfVersion = PdfVersion::V1_7;

impl EditedDocument {
    /// Writes the elements of `added` after those the document has.
    ///
    /// A document without any is not declared to be tagged, since what it had before is not.
    ///
    /// # Errors
    /// Fails when an element is invalid or refers to something that is not in the document.
    pub(crate) fn add_structure(&mut self, added: &StructureTree) -> WriteResult<()> {
        for object in added.tagged_objects() {
            // Collects the object among the changed ones, since it is given a key.
            self.edit_dictionary(object, |_| {})?;
        }
        let root = match self.structure_node()? {
            Some(node) => StructureRoot::read(node, added, &self.reader()),
            None => StructureRoot::new(added, ADDED_TYPES, &mut self.assets.objects)?,
        };
        let written = root.write(added, &mut self.assets.objects)?;
        self.edit_catalog(|catalog| {
            catalog.insert(
                b"StructTreeRoot",
                ObjectVariant::Reference(written.root.id()),
            );
        })
    }

    /// Makes the structure element of the annotation `from`, which has the key `key` in the
    /// parent tree, refer to it as `to`, the object that holds it now.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read.
    pub(crate) fn move_tagged_annotation(
        &mut self,
        key: i64,
        from: ObjectId,
        to: ObjectId,
    ) -> WriteResult<()> {
        let Some(root) = self.structure_node()? else {
            return Ok(());
        };
        let reader = self.reader();
        let parents = ParentTree::read(&root.entries, iter::empty(), &reader);
        let Some(object) = parents.annotation_element(key) else {
            return Ok(());
        };
        let Ok(entries) = reader.read_indirect(object) else {
            return Ok(());
        };
        let mut element = StructureNode { object, entries };
        let mut kids = element.kids(&reader);
        for kid in &mut kids {
            let Ok(mut content) = reader.read::<Dictionary>(kid) else {
                continue;
            };
            if content.reference(b"Obj") == Some(from) {
                content.insert(b"Obj", ObjectVariant::Reference(to));
                *kid = ObjectVariant::Dictionary(content);
            }
        }
        drop(reader);
        element
            .entries
            .insert(b"K", ObjectVariant::Array(kids.into()));
        let element = ObjectVariant::Dictionary(element.entries);
        self.assets.objects.replace(object, element);
        Ok(())
    }

    /// The root of the structure tree, if the document has one. One held by the catalog
    /// becomes an object.
    pub(crate) fn structure_node(&mut self) -> WriteResult<Option<StructureNode>> {
        let catalog = self.catalog()?;
        let Some(entries) = self.reader().lenient(&catalog, b"StructTreeRoot") else {
            return Ok(None);
        };
        let object = match catalog.reference(b"StructTreeRoot") {
            Some(id) => id,
            None => self.assets.objects.allocate()?,
        };
        Ok(Some(StructureNode { object, entries }))
    }
}

impl StructureRoot {
    /// Reads the root `node` of an existing tree, to which the elements of `added` are to be
    /// added. What is damaged is left out, since viewers cannot read it either.
    fn read(
        node: StructureNode,
        added: &StructureTree,
        reader: &ObjectReader<EditedObjects<'_>>,
    ) -> Self {
        let top_level = node.kids(reader);
        let document = match top_level.as_slice() {
            [ObjectVariant::Reference(only)] => reader
                .read_indirect::<Dictionary>(*only)
                .ok()
                .map(|entries| StructureNode {
                    object: *only,
                    entries,
                })
                .filter(|element| element.is_document(reader)),
            _ => None,
        };
        let kids = match &document {
            Some(document) => document.kids(reader),
            None => top_level,
        };
        Self {
            document,
            kids,
            version: ADDED_TYPES,
            namespace: None,
            roles: RoleMap {
                entries: reader
                    .lenient(&node.entries, b"RoleMap")
                    .unwrap_or_default(),
            },
            identifiers: NameTree::read(node.entries.get(b"IDTree"), reader),
            parents: ParentTree::read(&node.entries, added.tagged_objects().into_iter(), reader),
            node,
        }
    }
}

impl StructureNode {
    /// Whether this is an element for a whole document.
    fn is_document(&self, reader: &ObjectReader<EditedObjects<'_>>) -> bool {
        let role: Option<PdfName> = reader.lenient(&self.entries, b"S");
        role.is_some_and(|role| role.as_bytes() == b"Document")
    }
}
