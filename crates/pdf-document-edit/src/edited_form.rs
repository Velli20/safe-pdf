//! Changes to the form of an existing document.

use std::collections::BTreeSet;

use pdf_object_reader::{
    ObjectAccess, ObjectReader, dictionary::Dictionary, object_id::ObjectId,
    object_kind::ObjectKind, object_variant::ObjectVariant, pdf_array::PdfArray, pdf_name::PdfName,
};

use crate::{
    edited_objects::EditedObjects,
    error::DocumentEditResult,
    field_ancestry::FieldAncestry,
    object_editor::ObjectEditor,
    stored_field::{NAME_SEPARATOR, StoredField},
};

/// The `/SigFlags` of a form with a signature: there are signatures, and changes may only be
/// appended to the file.
pub const SIGNED_FORM_FLAGS: i64 = 0b11;

/// The form of an edited document, with every entry it has.
pub struct EditedForm {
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
    pub fn read(document: EditedObjects<'_>) -> DocumentEditResult<Self> {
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
    pub fn remove_xfa(&mut self) {
        self.changed |= self.dictionary.take(b"XFA").is_some();
    }

    /// The fonts that the appearances of fields can name.
    ///
    /// # Errors
    /// Fails when the resources of the form cannot be read.
    pub fn fonts(&self, document: EditedObjects<'_>) -> DocumentEditResult<Dictionary> {
        let reader = document.reader();
        let resources: Option<Dictionary> = reader.optional(&self.dictionary, b"DR")?;
        let fonts = resources.map(|resources| reader.optional(&resources, b"Font"));
        Ok(fonts.transpose()?.flatten().unwrap_or_default())
    }

    /// Replaces the fonts that the appearances of fields can name.
    ///
    /// # Errors
    /// Fails when the resources of the form cannot be read.
    pub fn set_fonts(
        &mut self,
        fonts: Dictionary,
        document: EditedObjects<'_>,
    ) -> DocumentEditResult<()> {
        let resources: Option<Dictionary> = document.reader().optional(&self.dictionary, b"DR")?;
        let mut resources = resources.unwrap_or_default();
        resources.insert(b"Font", ObjectVariant::Dictionary(fonts));
        self.dictionary
            .insert(b"DR", ObjectVariant::Dictionary(resources));
        self.changed = true;
        Ok(())
    }

    /// The entries of the form.
    pub fn entries(&self) -> &Dictionary {
        &self.dictionary
    }

    /// Makes viewers draw the fields anew when they open the document.
    pub fn request_appearances(&mut self) {
        self.dictionary
            .insert(b"NeedAppearances", ObjectVariant::Boolean(true));
        self.changed = true;
    }

    /// The objects of all fields, groups and widgets the form lists.
    pub fn nodes(&self, document: EditedObjects<'_>) -> BTreeSet<ObjectId> {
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

    /// Declares that one of the fields holds a signature.
    pub fn declare_signature(&mut self) {
        self.dictionary
            .insert(b"SigFlags", ObjectVariant::Integer(SIGNED_FORM_FLAGS));
        self.changed = true;
    }

    /// The fields that have a type. What cannot be read is left out.
    pub fn fields(&self, document: EditedObjects<'_>) -> Vec<ExistingField> {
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
    pub fn remove_field(
        &mut self,
        id: ObjectId,
        document: &mut ObjectEditor<'_>,
    ) -> DocumentEditResult<()> {
        let group = self.unlist(id, document)?;
        document.changed.replace(id, ObjectVariant::Null);
        self.remove_if_empty(group, document)
    }

    /// Takes the field or group `id` out of the list it is in, and returns the group it was in.
    ///
    /// # Errors
    /// Fails when it or the list cannot be read.
    pub(crate) fn unlist(
        &mut self,
        id: ObjectId,
        document: &mut ObjectEditor<'_>,
    ) -> DocumentEditResult<Option<ObjectId>> {
        let reader = document.reader();
        let node = StoredField::read(id, &reader)?;
        let group = FieldAncestry::above(&node.entries, &reader).next();
        let group = group.and_then(|group| group.object);
        drop(reader);
        let mut members = self.members(group, document.objects())?;
        members.retain(|member| *member != ObjectVariant::Reference(id));
        self.set_members(group, members, document)?;
        Ok(group)
    }

    /// Removes `group` when nothing is in it, and then those above that this leaves empty.
    ///
    /// # Errors
    /// Fails when a group cannot be read.
    pub(crate) fn remove_if_empty(
        &mut self,
        group: Option<ObjectId>,
        document: &mut ObjectEditor<'_>,
    ) -> DocumentEditResult<()> {
        let mut next = group;
        while let Some(group) = next {
            // It can be gone already when several fields left it.
            if !document.objects().has_object(group)
                || !self.members(Some(group), document.objects())?.is_empty()
            {
                return Ok(());
            }
            next = self.unlist(group, document)?;
            document.changed.replace(group, ObjectVariant::Null);
        }
        Ok(())
    }

    /// The objects of the calculated fields, in the order in which they are calculated. Those
    /// that are gone are left out.
    pub fn calculated_fields(&self, document: EditedObjects<'_>) -> Vec<ObjectId> {
        let order: Option<PdfArray> = document.reader().lenient(&self.dictionary, b"CO");
        let order = order.unwrap_or_default().into_iter();
        order
            .filter_map(|field| match field {
                ObjectVariant::Reference(id) => Some(id),
                _ => None,
            })
            .filter(|id| document.has_object(*id))
            .collect()
    }

    /// Sets the calculated fields, in the order in which they are calculated.
    pub fn set_calculated_fields(&mut self, order: Vec<ObjectId>) {
        if order.is_empty() {
            self.changed |= self.dictionary.take(b"CO").is_some();
            return;
        }
        let order = order.into_iter().map(ObjectVariant::Reference).collect();
        self.dictionary.insert(b"CO", ObjectVariant::Array(order));
        self.changed = true;
    }

    /// The fields and groups in `group`, or those in none.
    pub fn members(
        &self,
        group: Option<ObjectId>,
        document: EditedObjects<'_>,
    ) -> DocumentEditResult<Vec<ObjectVariant>> {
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
    pub fn set_members(
        &mut self,
        group: Option<ObjectId>,
        members: Vec<ObjectVariant>,
        document: &mut ObjectEditor<'_>,
    ) -> DocumentEditResult<()> {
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
    pub fn write(self, document: &mut ObjectEditor<'_>) -> DocumentEditResult<()> {
        if !self.changed {
            return Ok(());
        }
        let object = match self.object {
            Some(object) => object,
            None => {
                let object = document.changed.allocate()?;
                document.edit_catalog(|catalog| {
                    catalog.insert(b"AcroForm", ObjectVariant::Reference(object));
                })?;
                object
            }
        };
        document
            .changed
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
pub struct ExistingField {
    /// The object holding the field.
    pub object: ObjectId,
    /// The full name.
    pub name: String,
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
    pub fn is_signature(&self) -> bool {
        self.kind
            .as_ref()
            .is_some_and(|kind| kind.as_bytes() == b"Sig")
    }

    /// Whether the field holds a signature.
    pub fn is_signed(&self) -> bool {
        self.is_signature() && self.has_value
    }
}
