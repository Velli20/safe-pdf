//! Changes to the form of an existing document.

use std::collections::BTreeSet;

use pdf_object_reader::{
    ObjectAccess, ObjectReader, dictionary::Dictionary, object_id::ObjectId,
    object_kind::ObjectKind, object_variant::ObjectVariant, pdf_array::PdfArray, pdf_name::PdfName,
};

use crate::{
    edited_document::EditedDocument,
    edited_objects::EditedObjects,
    error::{WriteError, WriteResult},
    field_ancestry::FieldAncestry,
    field_tree::{FieldNodeContent, FieldTree, NAME_SEPARATOR},
    form_font::FormFont,
    interactive_form::{InteractiveFormBuilder, SIGNED_FORM_FLAGS},
    stored_field::StoredField,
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
        let object = catalog
            .reference(b"AcroForm")
            .filter(|_| dictionary.is_some());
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
                    && let Ok(node) = StoredField::read(id, &reader)
                {
                    pending.extend(node.kids(&reader));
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
                .filter_map(|member| StoredField::from_member(member, &reader).ok())
                .find(|existing| existing.name(&reader).as_ref() == Some(&node.name));
            drop(reader);
            let Some(named) = named else {
                let object = added.write_node(node, group, &mut document.assets.objects)?;
                members.push(ObjectVariant::Reference(object));
                continue;
            };
            match (named.as_group(), &node.content) {
                (Some(group), FieldNodeContent::Group(tree)) => {
                    self.place(tree, Some(group), added, document)?;
                }
                _ => return Err(WriteError::FieldNameTaken(node.name.clone())),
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
            let Ok(node) = StoredField::from_member(&node, &reader) else {
                continue;
            };
            let Some(object) = node.object else {
                continue;
            };
            let name = node.name(&reader);
            // Kids without a name are widgets.
            if (name.is_none() && group.is_some()) || !visited.insert(object.number) {
                continue;
            }
            let field = ExistingField::read(object, &node, name, group.as_ref(), &reader);
            for node in node.kids(&reader).unwrap_or_default() {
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

    /// Unlists the field `id`, along with the groups this leaves empty. One whose group cannot
    /// be read counts as being in none.
    ///
    /// # Errors
    /// Fails when the field or the list it is in cannot be read.
    pub(crate) fn remove_field(
        &mut self,
        id: ObjectId,
        document: &mut EditedDocument,
    ) -> WriteResult<()> {
        let mut removed = id;
        loop {
            let reader = document.reader();
            let node = StoredField::read(removed, &reader)?;
            let group = FieldAncestry::above(&node.entries, &reader).next();
            let group = group.and_then(|group| group.object);
            drop(reader);
            document
                .assets
                .objects
                .replace(removed, ObjectVariant::Null);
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
        let members: PdfArray = match group {
            Some(group) => StoredField::read(group, &reader)?.kids(&reader)?,
            None => reader
                .optional(&self.dictionary, b"Fields")?
                .unwrap_or_default(),
        };
        Ok(members.into_iter().collect())
    }

    /// Replaces the fields and groups in `group`, or those in none.
    pub(crate) fn set_members(
        &mut self,
        group: Option<ObjectId>,
        members: Vec<ObjectVariant>,
        document: &mut EditedDocument,
    ) -> WriteResult<()> {
        let Some(group) = group else {
            self.dictionary
                .insert(b"Fields", ObjectVariant::Array(members.into()));
            self.changed = true;
            return Ok(());
        };
        document.edit_field(group, |group| group.set_kids(members.into()))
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
    /// Reads the field `node`, which the object `object` holds and which is named `name` in
    /// `group`.
    fn read(
        object: ObjectId,
        node: &StoredField,
        name: Option<String>,
        group: Option<&Self>,
        reader: &ObjectReader<EditedObjects<'_>>,
    ) -> Self {
        let name = name.unwrap_or_default();
        let has_value = node.entries.get(b"V").is_some_and(|value| {
            let value = reader.session().resolve(value);
            value.is_ok_and(|value| value.kind() != ObjectKind::Null)
        });
        Self {
            object,
            name: match group {
                Some(group) => format!("{}{NAME_SEPARATOR}{name}", group.name),
                None => name,
            },
            kind: node.kind(reader).or_else(|| group?.kind.clone()),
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
