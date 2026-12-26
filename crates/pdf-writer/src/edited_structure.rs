//! Changes to the logical structure of an existing document.

use pdf_object_reader::{
    ObjectReader, dictionary::Dictionary, object_variant::ObjectVariant, pdf_name::PdfName,
};

use crate::{
    edited_document::EditedDocument,
    edited_objects::EditedObjects,
    error::WriteResult,
    name_tree::NameTree,
    parent_tree::ParentTree,
    role_map::RoleMap,
    save_options::PdfVersion,
    structure_root::{StructureNode, StructureRoot},
    structure_tree::StructureTree,
};

/// The version whose structure types added elements use. Those of PDF 1.7 are known to every
/// later version.
const ADDED_TYPES: PdfVersion = PdfVersion::V1_7;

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

    /// The root of the structure tree, if the document has one. One held by the catalog
    /// becomes an object.
    fn structure_node(&mut self) -> WriteResult<Option<StructureNode>> {
        let catalog = self.catalog()?;
        let entries = self.reader().optional(&catalog, b"StructTreeRoot");
        let Some(entries) = entries.ok().flatten() else {
            return Ok(None);
        };
        let object = match catalog.get(b"StructTreeRoot") {
            Some(ObjectVariant::Reference(id)) => *id,
            _ => self.assets.objects.allocate()?,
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
        let roles = reader.optional(&node.entries, b"RoleMap");
        Self {
            document,
            kids,
            version: ADDED_TYPES,
            namespace: None,
            roles: RoleMap {
                entries: roles.ok().flatten().unwrap_or_default(),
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
        let role: Option<PdfName> = reader.optional(&self.entries, b"S").ok().flatten();
        role.is_some_and(|role| role.as_bytes() == b"Document")
    }
}
