//! New names for the fields of an existing form.

use std::collections::BTreeSet;

use pdf_object_reader::{object_id::ObjectId, object_variant::ObjectVariant};
use pdf_object_writer::{TextString, ToPdfObject};

use crate::{
    edited_form::EditedForm,
    error::{DocumentEditError, DocumentEditResult},
    field_ancestry::FieldAncestry,
    field_placement::FieldPlacement,
    object_editor::ObjectEditor,
    stored_field::{INHERITED_ENTRIES, NAME_SEPARATOR, StoredField},
};

/// A field that gets another name.
#[derive(Debug, Clone)]
pub struct RenamedFieldObject {
    /// The object holding the field.
    pub object: ObjectId,
    /// The full name it had.
    pub from: String,
    /// The full name it gets.
    pub to: String,
}

impl RenamedFieldObject {
    /// The part of the new name that the field has to state in the group it is in, where it
    /// states `stated` so far; `None` when it has to leave the group.
    fn own_name(&self, stated: &str) -> Option<&str> {
        let group = self.from.strip_suffix(stated)?;
        let name = self.to.strip_prefix(group)?;
        (!name.contains(NAME_SEPARATOR)).then_some(name)
    }
}

/// Renames fields all at once, so that they can take over names from each other.
pub struct FieldRenaming<'a> {
    /// The form.
    pub form: &'a mut EditedForm,
    /// The fields.
    pub renamed: &'a [RenamedFieldObject],
}

impl FieldRenaming<'_> {
    /// Renames the fields. Those that get into another group keep what they took from the ones
    /// they were in. Groups are created as needed, and removed when they become empty.
    ///
    /// # Errors
    /// Fails halfway when a name is taken, a field would take a value from its new group, or
    /// something cannot be read.
    pub fn apply(self, document: &mut ObjectEditor<'_>) -> DocumentEditResult<()> {
        let mut left = Vec::new();
        let mut staying = Vec::new();
        let mut moving = Vec::new();
        for field in self.renamed {
            let reader = document.reader();
            let stated = StoredField::read(field.object, &reader)?.name(&reader);
            drop(reader);
            if let Some(name) = field.own_name(&stated.unwrap_or_default()) {
                staying.push(StayingField { field, name });
            } else {
                Self::fill_inherited(field.object, document)?;
                left.push(self.form.unlist(field.object, document)?);
                moving.push(field);
            }
            document.edit_field(field.object, |node| {
                node.entries.take(b"T");
            })?;
        }
        for field in staying {
            field.rename(self.form, document)?;
        }
        let mut placement = FieldPlacement::new(self.form);
        for field in &moving {
            let path: Vec<_> = field
                .to
                .split(NAME_SEPARATOR)
                .map(ToOwned::to_owned)
                .collect();
            let name = placement.place(&path, field.object, document)?;
            if name != field.to {
                return Err(DocumentEditError::FieldNameTaken(field.to.clone()));
            }
        }
        placement.finish(document)?;
        for field in moving {
            Self::check_group(field, document)?;
        }
        for group in left {
            self.form.remove_if_empty(group, document)?;
        }
        Ok(())
    }

    /// Makes the field `object` state what it takes from the groups above.
    fn fill_inherited(object: ObjectId, document: &mut ObjectEditor<'_>) -> DocumentEditResult<()> {
        let reader = document.reader();
        let mut field = StoredField::read(object, &reader)?;
        let groups: Vec<_> = FieldAncestry::above(&field.entries, &reader).collect();
        drop(reader);
        for group in groups {
            field
                .entries
                .fill_absent(&group.entries, &INHERITED_ENTRIES);
        }
        document
            .changed
            .replace(object, ObjectVariant::Dictionary(field.entries));
        Ok(())
    }

    /// Keeps the moved `field` from taking anything from the groups it is in now.
    fn check_group(
        field: &RenamedFieldObject,
        document: &mut ObjectEditor<'_>,
    ) -> DocumentEditResult<()> {
        let reader = document.reader();
        let mut node = StoredField::read(field.object, &reader)?;
        let groups: Vec<_> = FieldAncestry::above(&node.entries, &reader).collect();
        drop(reader);
        let mut is_changed = false;
        for key in INHERITED_ENTRIES {
            let is_stated = groups.iter().any(|group| group.entries.get(key).is_some());
            if !is_stated || node.entries.get(key).is_some() {
                continue;
            }
            if !matches!(key, b"Ff" | b"Q") {
                return Err(DocumentEditError::InheritedFieldEntry(field.to.clone()));
            }
            node.entries.insert(key, ObjectVariant::Integer(0));
            is_changed = true;
        }
        if is_changed {
            document
                .changed
                .replace(field.object, ObjectVariant::Dictionary(node.entries));
        }
        Ok(())
    }
}

/// A field that gets another name in the group it is in.
struct StayingField<'a> {
    /// The field.
    field: &'a RenamedFieldObject,
    /// The name it has in the group.
    name: &'a str,
}

impl StayingField<'_> {
    /// Gives the field its new name.
    fn rename(&self, form: &EditedForm, document: &mut ObjectEditor<'_>) -> DocumentEditResult<()> {
        let object = self.field.object;
        let reader = document.reader();
        let node = StoredField::read(object, &reader)?;
        let group = FieldAncestry::above(&node.entries, &reader).next();
        let members = form.members(group.and_then(|group| group.object), document.objects())?;
        let names: BTreeSet<_> = members
            .iter()
            .filter_map(|member| {
                StoredField::from_member(member, &reader)
                    .ok()?
                    .name(&reader)
            })
            .collect();
        drop(reader);
        if names.contains(self.name) {
            return Err(DocumentEditError::FieldNameTaken(self.field.to.clone()));
        }
        let name = TextString(self.name).to_pdf_object(document.changed)?;
        document.edit_field(object, |node| node.set_name(name))
    }
}
