//! Changes to the form of an existing document.

use std::{collections::BTreeSet, sync::Arc};

use pdf_object_reader::{
    ObjectAccess, ObjectReader, dictionary::Dictionary, object_id::ObjectId,
    object_kind::ObjectKind, object_variant::ObjectVariant, pdf_array::PdfArray, pdf_name::PdfName,
    text_string,
};

use crate::{
    edited_document::EditedDocument,
    edited_objects::EditedObjects,
    error::{WriteError, WriteResult},
    field_tree::{FieldNodeContent, FieldTree, NAME_SEPARATOR},
    form_font::FormFont,
    interactive_form::{InteractiveFormBuilder, SIGNED_FORM_FLAGS},
};

/// The form of an edited document, with every entry it has.
pub(crate) struct EditedForm {
    /// The object holding the form; `None` when the catalog holds it, or there is none.
    object: Option<ObjectId>,
    /// The entries.
    dictionary: Dictionary,
    /// Whether the form differs from the one in the source document.
    changed: bool,
}

impl EditedForm {
    /// Reads the form of `document`. One without a form has an empty one.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read.
    pub(crate) fn read(document: &EditedDocument) -> WriteResult<Self> {
        let catalog = document.catalog()?;
        let reader = document.reader();
        let dictionary: Option<Dictionary> = reader.lenient(&catalog, b"AcroForm");
        let object = match catalog.get(b"AcroForm") {
            Some(ObjectVariant::Reference(id)) if dictionary.is_some() => Some(*id),
            _ => None,
        };
        Ok(Self {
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
        document: &mut EditedDocument,
    ) -> WriteResult<()> {
        let mut known = self.fonts(document)?;
        let count = known.len();
        for font in fonts {
            if known.get(font.resource_name()).is_none() {
                let font_object = document.assets.objects.add(font)?;
                known.insert(
                    font.resource_name(),
                    ObjectVariant::Reference(font_object.id()),
                );
            }
        }
        if known.len() > count {
            self.set_fonts(known, document)?;
        }
        Ok(())
    }

    /// The fonts that the appearances of fields can name.
    ///
    /// # Errors
    /// Fails when the resources of the form cannot be read.
    pub(crate) fn fonts(&self, document: &EditedDocument) -> WriteResult<Dictionary> {
        let reader = document.reader();
        let resources: Option<Dictionary> = reader.optional(&self.dictionary, b"DR")?;
        let fonts = resources.map(|resources| reader.optional(&resources, b"Font"));
        Ok(fonts.transpose()?.flatten().unwrap_or_default())
    }

    /// Replaces the fonts that the appearances of fields can name.
    ///
    /// # Errors
    /// Fails when the resources of the form cannot be read.
    pub(crate) fn set_fonts(
        &mut self,
        fonts: Dictionary,
        document: &EditedDocument,
    ) -> WriteResult<()> {
        let resources: Option<Dictionary> = document.reader().optional(&self.dictionary, b"DR")?;
        let mut resources = resources.unwrap_or_default();
        resources.insert(b"Font", ObjectVariant::Dictionary(fonts));
        self.dictionary
            .insert(b"DR", ObjectVariant::Dictionary(resources));
        self.changed = true;
        Ok(())
    }

    /// The entries of the form.
    pub(crate) fn entries(&self) -> &Dictionary {
        &self.dictionary
    }

    /// Makes viewers draw the fields anew when they open the document.
    pub(crate) fn request_appearances(&mut self) {
        self.dictionary
            .insert(b"NeedAppearances", ObjectVariant::Boolean(true));
        self.changed = true;
    }

    /// The objects of all fields, groups and widgets the form lists.
    pub(crate) fn nodes(&self, document: &EditedDocument) -> BTreeSet<ObjectId> {
        let reader = document.reader();
        let mut nodes = BTreeSet::new();
        let mut pending: Vec<PdfArray> = reader
            .lenient(&self.dictionary, b"Fields")
            .into_iter()
            .collect();
        while let Some(members) = pending.pop() {
            for member in members {
                if let ObjectVariant::Reference(id) = member
                    && nodes.insert(id)
                    && let Ok(node) = reader.read_indirect::<Dictionary>(id)
                {
                    pending.extend(reader.lenient::<PdfArray>(&node, b"Kids"));
                }
            }
        }
        nodes
    }

    /// Writes the fields of `added` and lists them, in the groups the form already has where
    /// their names say so.
    ///
    /// # Errors
    /// Fails when a name is taken or the value of a field cannot be written.
    pub(crate) fn add_fields(
        &mut self,
        added: &InteractiveFormBuilder,
        document: &mut EditedDocument,
    ) -> WriteResult<()> {
        self.place(&added.names, None, added, document)
    }

    /// Writes the fields and groups in `tree` below the existing group `group`.
    fn place(
        &mut self,
        tree: &FieldTree,
        group: Option<ObjectId>,
        added: &InteractiveFormBuilder,
        document: &mut EditedDocument,
    ) -> WriteResult<()> {
        let mut members = self.members(group, document)?;
        let count = members.len();
        for node in &tree.nodes {
            let reader = document.reader();
            let named = members
                .iter()
                .take(count)
                .map(|member| ExistingNode::read(member, &reader))
                .find(|existing| existing.name.as_deref() == Some(&*node.name));
            drop(reader);
            match (named, &node.content) {
                (None, _) => {
                    let object = added.write_node(node, group, &mut document.assets.objects)?;
                    members.push(ObjectVariant::Reference(object));
                }
                (
                    Some(ExistingNode {
                        group: Some(group), ..
                    }),
                    FieldNodeContent::Group(tree),
                ) => self.place(tree, Some(group), added, document)?,
                (Some(_), _) => return Err(WriteError::FieldNameTaken(node.name.clone())),
            }
        }
        if members.len() > count {
            self.set_members(group, members, document)?;
        }
        Ok(())
    }

    /// Declares that one of the fields holds a signature.
    pub(crate) fn declare_signature(&mut self) {
        self.dictionary
            .insert(b"SigFlags", ObjectVariant::Integer(SIGNED_FORM_FLAGS));
        self.changed = true;
    }

    /// The fields that have a type. What cannot be read is left out.
    pub(crate) fn fields(&self, document: &EditedDocument) -> Vec<ExistingField> {
        let reader = document.reader();
        let top_level = reader.lenient::<PdfArray>(&self.dictionary, b"Fields");
        let mut fields = Vec::new();
        let mut visited = BTreeSet::new();
        let mut pending: Vec<_> = top_level
            .into_iter()
            .flatten()
            .map(|node| PendingNode { node, group: None })
            .collect();
        while let Some(PendingNode { node, group }) = pending.pop() {
            let ObjectVariant::Reference(object) = node else {
                continue;
            };
            let Ok(dictionary) = reader.read_indirect::<Dictionary>(object) else {
                continue;
            };
            let name = ExistingNode::read(&node, &reader).name;
            // Kids without a name are widgets.
            if (name.is_none() && group.is_some()) || !visited.insert(object.number) {
                continue;
            }
            let field = ExistingField::read(object, &dictionary, name, group.as_ref(), &reader);
            let kids = reader.lenient::<PdfArray>(&dictionary, b"Kids");
            for node in kids.into_iter().flatten() {
                pending.push(PendingNode {
                    node,
                    group: Some(field.clone()),
                });
            }
            if field.kind.is_some() {
                fields.push(field);
            }
        }
        fields
    }

    /// Unlists the field `id`, along with the groups this leaves empty.
    ///
    /// # Errors
    /// Fails when the field or a group above it cannot be read.
    pub(crate) fn remove_field(
        &mut self,
        id: ObjectId,
        document: &mut EditedDocument,
    ) -> WriteResult<()> {
        let mut removed = id;
        loop {
            let node: Dictionary = document.reader().read_indirect(removed)?;
            document
                .assets
                .objects
                .replace(removed, ObjectVariant::Null);
            let group = match node.get(b"Parent") {
                Some(ObjectVariant::Reference(id)) => Some(*id),
                _ => None,
            };
            let mut members = self.members(group, document)?;
            members.retain(|member| *member != ObjectVariant::Reference(removed));
            let is_empty = members.is_empty();
            self.set_members(group, members, document)?;
            match group {
                Some(group) if is_empty => removed = group,
                _ => return Ok(()),
            }
        }
    }

    /// The fields and groups in `group`, or those in none.
    pub(crate) fn members(
        &self,
        group: Option<ObjectId>,
        document: &EditedDocument,
    ) -> WriteResult<Vec<ObjectVariant>> {
        let reader = document.reader();
        let members: Option<PdfArray> = match group {
            Some(group) => reader.optional(&reader.read_indirect(group)?, b"Kids")?,
            None => reader.optional(&self.dictionary, b"Fields")?,
        };
        Ok(members
            .map(|members| members.into_iter().collect())
            .unwrap_or_default())
    }

    /// Replaces the fields and groups in `group`, or those in none.
    pub(crate) fn set_members(
        &mut self,
        group: Option<ObjectId>,
        members: Vec<ObjectVariant>,
        document: &mut EditedDocument,
    ) -> WriteResult<()> {
        let members = ObjectVariant::Array(members.into());
        let Some(group) = group else {
            self.dictionary.insert(b"Fields", members);
            self.changed = true;
            return Ok(());
        };
        document.edit_dictionary(group, |group| {
            group.insert(b"Kids", members);
        })
    }

    /// Writes the form if it changed.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read or no object numbers are left.
    pub(crate) fn write(self, document: &mut EditedDocument) -> WriteResult<()> {
        if !self.changed {
            return Ok(());
        }
        let object = match self.object {
            Some(object) => object,
            None => {
                let object = document.assets.objects.allocate()?;
                document.edit_catalog(|catalog| {
                    catalog.insert(b"AcroForm", ObjectVariant::Reference(object));
                })?;
                object
            }
        };
        document
            .assets
            .objects
            .replace(object, ObjectVariant::Dictionary(self.dictionary));
        Ok(())
    }
}

/// An element of a list of fields that has not been read yet.
struct PendingNode {
    /// The element.
    node: ObjectVariant,
    /// The group it is in.
    group: Option<ExistingField>,
}

/// A field of the source document, or a group while its fields are read.
#[derive(Clone)]
pub(crate) struct ExistingField {
    /// The object holding the field.
    pub(crate) object: ObjectId,
    /// The full name.
    pub(crate) name: String,
    /// The type, which may be stated by a group above.
    kind: Option<PdfName>,
    /// Whether the field or a group above states a value.
    has_value: bool,
}

impl ExistingField {
    /// Reads the field `object` with the entries `dictionary`, which is named `name` in
    /// `group`.
    fn read(
        object: ObjectId,
        dictionary: &Dictionary,
        name: Option<String>,
        group: Option<&Self>,
        reader: &ObjectReader<EditedObjects<'_>>,
    ) -> Self {
        let name = name.unwrap_or_default();
        let kind: Option<PdfName> = reader.lenient(dictionary, b"FT");
        let has_value = dictionary.get(b"V").is_some_and(|value| {
            let value = reader.session().resolve(value);
            value.is_ok_and(|value| value.kind() != ObjectKind::Null)
        });
        Self {
            object,
            name: match group {
                Some(group) => format!("{}{NAME_SEPARATOR}{name}", group.name),
                None => name,
            },
            kind: kind.or_else(|| group?.kind.clone()),
            has_value: has_value || group.is_some_and(|group| group.has_value),
        }
    }

    /// Whether the field is for signatures.
    pub(crate) fn is_signature(&self) -> bool {
        self.kind
            .as_ref()
            .is_some_and(|kind| kind.as_bytes() == b"Sig")
    }

    /// Whether the field holds a signature.
    pub(crate) fn is_signed(&self) -> bool {
        self.is_signature() && self.has_value
    }
}

/// A field or group of the source document.
pub(crate) struct ExistingNode {
    /// The part of its full name that the groups above do not state.
    pub(crate) name: Option<String>,
    /// The object holding the node, if fields can be added to it.
    pub(crate) group: Option<ObjectId>,
}

impl ExistingNode {
    /// Reads the element `member` of a list of fields. An unreadable one has no name.
    pub(crate) fn read(member: &ObjectVariant, reader: &ObjectReader<EditedObjects<'_>>) -> Self {
        let node: Dictionary = reader.read(member).unwrap_or_default();
        let name: Option<Arc<[u8]>> = reader.lenient(&node, b"T");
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
