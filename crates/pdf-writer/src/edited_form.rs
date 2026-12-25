//! Changes to the form of an existing document.

use std::{collections::BTreeSet, sync::Arc};

use pdf_document::document::PdfDocument;
use pdf_object_reader::{
    ObjectReader, dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_array::PdfArray, text_string,
};

use crate::{
    edited_catalog::EditedCatalog,
    edited_objects::EditedObjects,
    error::{WriteError, WriteResult},
    field_tree::{FieldNodeContent, FieldTree},
    form_font::FormFont,
    interactive_form::InteractiveFormBuilder,
    object_store::ObjectStore,
};

/// The form of an edited document, with every entry it has.
pub(crate) struct EditedForm<'a> {
    /// The document as it was read.
    document: &'a PdfDocument,
    /// The object holding the form; `None` when the catalog holds it, or there is none.
    object: Option<ObjectId>,
    /// The entries.
    dictionary: Dictionary,
    /// Whether the form differs from the one in the source document.
    changed: bool,
}

impl<'a> EditedForm<'a> {
    /// Reads the form of `document` with the changes in `objects`. A document without a form
    /// has an empty one.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read.
    pub(crate) fn read(document: &'a PdfDocument, objects: &ObjectStore) -> WriteResult<Self> {
        let catalog = EditedCatalog::read(document, objects)?.dictionary;
        let reader = EditedObjects::new(document, objects).reader();
        let dictionary: Option<Dictionary> = reader.optional(&catalog, b"AcroForm").ok().flatten();
        let object = match catalog.get(b"AcroForm") {
            Some(ObjectVariant::Reference(id)) if dictionary.is_some() => Some(*id),
            _ => None,
        };
        Ok(Self {
            document,
            object,
            dictionary: dictionary.unwrap_or_default(),
            changed: false,
        })
    }

    /// Removes the description of the form in another format, which has its own copy of the
    /// fields and would still show them as they were.
    pub(crate) fn remove_xfa(&mut self) {
        self.changed |= self.dictionary.take(b"XFA").is_some();
    }

    /// Adds those of `fonts` the form has no font by the same name for.
    ///
    /// # Errors
    /// Fails when no object numbers are left.
    pub(crate) fn add_fonts(
        &mut self,
        fonts: &BTreeSet<FormFont>,
        objects: &mut ObjectStore,
    ) -> WriteResult<()> {
        let reader = self.reader(objects);
        let mut resources: Dictionary = reader
            .optional(&self.dictionary, b"DR")?
            .unwrap_or_default();
        let mut known: Dictionary = reader.optional(&resources, b"Font")?.unwrap_or_default();
        drop(reader);
        let count = known.len();
        for font in fonts {
            if known.get(font.resource_name()).is_none() {
                let font_object = objects.add(font)?;
                known.insert(
                    font.resource_name(),
                    ObjectVariant::Reference(font_object.id()),
                );
            }
        }
        if known.len() == count {
            return Ok(());
        }
        resources.insert(b"Font", ObjectVariant::Dictionary(known));
        self.dictionary
            .insert(b"DR", ObjectVariant::Dictionary(resources));
        self.changed = true;
        Ok(())
    }

    /// Writes the fields of `added` and lists them, in the groups the form already has where
    /// their names say so.
    ///
    /// # Errors
    /// Fails when a name is taken or the value of a field cannot be written.
    pub(crate) fn add_fields(
        &mut self,
        added: &InteractiveFormBuilder,
        objects: &mut ObjectStore,
    ) -> WriteResult<()> {
        self.place(&added.names, None, added, objects)
    }

    /// Writes the fields and groups in `tree` below the existing group `group`.
    fn place(
        &mut self,
        tree: &FieldTree,
        group: Option<ObjectId>,
        added: &InteractiveFormBuilder,
        objects: &mut ObjectStore,
    ) -> WriteResult<()> {
        let mut members = self.members(group, objects)?;
        let count = members.len();
        for node in &tree.nodes {
            let reader = self.reader(objects);
            let named = members
                .iter()
                .take(count)
                .map(|member| ExistingNode::read(member, &reader))
                .find(|existing| existing.name.as_deref() == Some(&*node.name));
            drop(reader);
            match (named, &node.content) {
                (None, _) => members.push(added.write_node(node, group, objects)?),
                (
                    Some(ExistingNode {
                        group: Some(group), ..
                    }),
                    FieldNodeContent::Group(tree),
                ) => self.place(tree, Some(group), added, objects)?,
                (Some(_), _) => return Err(WriteError::FieldNameTaken(node.name.clone())),
            }
        }
        if members.len() > count {
            self.set_members(group, members, objects)?;
        }
        Ok(())
    }

    /// Unlists the field `id`, along with the groups this leaves empty.
    ///
    /// # Errors
    /// Fails when the field or a group above it cannot be read.
    pub(crate) fn remove_field(
        &mut self,
        id: ObjectId,
        objects: &mut ObjectStore,
    ) -> WriteResult<()> {
        let mut removed = id;
        loop {
            let node: Dictionary = self.reader(objects).read_indirect(removed)?;
            objects.replace(removed, ObjectVariant::Null);
            let group = match node.get(b"Parent") {
                Some(ObjectVariant::Reference(id)) => Some(*id),
                _ => None,
            };
            let mut members = self.members(group, objects)?;
            members.retain(|member| *member != ObjectVariant::Reference(removed));
            let is_empty = members.is_empty();
            self.set_members(group, members, objects)?;
            match group {
                Some(group) if is_empty => removed = group,
                _ => return Ok(()),
            }
        }
    }

    /// The fields and groups in `group`, or those in none.
    fn members(
        &self,
        group: Option<ObjectId>,
        objects: &ObjectStore,
    ) -> WriteResult<Vec<ObjectVariant>> {
        let reader = self.reader(objects);
        let members: Option<PdfArray> = match group {
            Some(group) => reader.optional(&reader.read_indirect(group)?, b"Kids")?,
            None => reader.optional(&self.dictionary, b"Fields")?,
        };
        Ok(members
            .map(|members| members.into_iter().collect())
            .unwrap_or_default())
    }

    /// Replaces the fields and groups in `group`, or those in none.
    fn set_members(
        &mut self,
        group: Option<ObjectId>,
        members: Vec<ObjectVariant>,
        objects: &mut ObjectStore,
    ) -> WriteResult<()> {
        let members = ObjectVariant::Array(members.into());
        let Some(group) = group else {
            self.dictionary.insert(b"Fields", members);
            self.changed = true;
            return Ok(());
        };
        objects.edit_dictionary(self.document, group, |group| {
            group.insert(b"Kids", members);
        })
    }

    /// A reader of the document's current state.
    fn reader<'read>(&self, objects: &'read ObjectStore) -> ObjectReader<EditedObjects<'read>>
    where
        'a: 'read,
    {
        EditedObjects::new(self.document, objects).reader()
    }

    /// Writes the form if it changed.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read or no object numbers are left.
    pub(crate) fn write(self, objects: &mut ObjectStore) -> WriteResult<()> {
        if !self.changed {
            return Ok(());
        }
        let object = match self.object {
            Some(object) => object,
            None => {
                let object = objects.allocate()?;
                let mut catalog = EditedCatalog::read(self.document, objects)?;
                catalog
                    .dictionary
                    .insert(b"AcroForm", ObjectVariant::Reference(object));
                catalog.write(objects);
                object
            }
        };
        objects.replace(object, ObjectVariant::Dictionary(self.dictionary));
        Ok(())
    }
}

/// A field or group of the source document.
struct ExistingNode {
    /// The part of its full name that the groups above do not state.
    name: Option<String>,
    /// The object holding the node, if fields can be added to it.
    group: Option<ObjectId>,
}

impl ExistingNode {
    /// Reads the element `member` of a list of fields. An unreadable one has no name.
    fn read(member: &ObjectVariant, reader: &ObjectReader<EditedObjects<'_>>) -> Self {
        let node: Dictionary = reader.read(member).unwrap_or_default();
        let name: Option<Arc<[u8]>> = reader.optional(&node, b"T").ok().flatten();
        // What has a type is a field, whose kids are widgets.
        let is_group = node.get(b"FT").is_none() && node.get(b"Kids").is_some();
        Self {
            name: name.and_then(|name| text_string::decode(&name).ok()),
            group: match member {
                ObjectVariant::Reference(id) if is_group => Some(*id),
                _ => None,
            },
        }
    }
}
