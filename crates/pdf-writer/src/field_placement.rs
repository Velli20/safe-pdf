//! Placement of copied fields in the form of an existing document.

use std::collections::{BTreeMap, btree_map::Entry};

use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
};
use pdf_object_writer::{TextString, ToPdfObject};

use crate::{
    edited_document::EditedDocument,
    edited_form::{EditedForm, ExistingNode},
    error::WriteResult,
    field_tree::NAME_SEPARATOR,
};

/// The fields and groups in one group, or those in none.
struct FieldLevel {
    /// Their objects.
    members: Vec<ObjectVariant>,
    /// Their names, with the object of those that are groups.
    names: BTreeMap<String, Option<ObjectId>>,
    /// Whether some were added.
    is_changed: bool,
}

impl FieldLevel {
    /// The name `name`, or one that starts with it when that is taken.
    fn free_name(&self, name: &str) -> String {
        if !self.names.contains_key(name) {
            return name.to_owned();
        }
        let mut number = 2_u64;
        loop {
            let candidate = format!("{name}_{number}");
            if !self.names.contains_key(&candidate) {
                return candidate;
            }
            number = number.saturating_add(1);
        }
    }

    /// Adds `object` with the name `name`.
    fn add(&mut self, name: &str, object: ObjectId, is_group: bool) {
        self.members.push(ObjectVariant::Reference(object));
        self.names
            .insert(name.to_owned(), is_group.then_some(object));
        self.is_changed = true;
    }
}

/// Lists fields in a form under names no other field has.
pub(crate) struct FieldPlacement<'a> {
    /// The form.
    form: &'a mut EditedForm,
    /// The groups read so far. Those in none are under `None`.
    levels: BTreeMap<Option<ObjectId>, FieldLevel>,
}

impl<'a> FieldPlacement<'a> {
    /// Starts to add fields to `form`.
    pub(crate) fn new(form: &'a mut EditedForm) -> Self {
        Self {
            form,
            levels: BTreeMap::new(),
        }
    }

    /// Lists the object `field` under the parts of a name in `path`, in the groups the form
    /// already has where they say so. Returns the full name it gets, which differs when another
    /// field has the name.
    ///
    /// # Errors
    /// Fails when a group or the field cannot be read, or no object numbers are left.
    pub(crate) fn place(
        &mut self,
        path: &[String],
        field: ObjectId,
        document: &mut EditedDocument,
    ) -> WriteResult<String> {
        let mut group = None;
        let mut full_name = String::new();
        let last = path.len().saturating_sub(1);
        for (index, part) in path.iter().enumerate() {
            let level = self.level(group, document)?;
            let known = level.names.get(part).copied().flatten();
            if let Some(known) = known.filter(|_| index < last) {
                full_name.push_str(part);
                full_name.push(NAME_SEPARATOR);
                group = Some(known);
                continue;
            }
            let name = level.free_name(part);
            let title = TextString(&name).to_pdf_object(&mut document.assets.objects)?;
            full_name.push_str(&name);
            let object = if index < last {
                document.assets.objects.allocate()?
            } else {
                field
            };
            level.add(&name, object, index < last);

            let mut entries: Dictionary = if index < last {
                Dictionary::default()
            } else {
                document.reader().read_indirect(field)?
            };
            entries.insert(b"T", title);
            match group {
                Some(group) => entries.insert(b"Parent", ObjectVariant::Reference(group)),
                None => entries.take(b"Parent"),
            };
            document
                .assets
                .objects
                .replace(object, ObjectVariant::Dictionary(entries));
            if index < last {
                full_name.push(NAME_SEPARATOR);
                group = Some(object);
            }
        }
        Ok(full_name)
    }

    /// The fields and groups in `group`.
    fn level(
        &mut self,
        group: Option<ObjectId>,
        document: &EditedDocument,
    ) -> WriteResult<&mut FieldLevel> {
        let entry = match self.levels.entry(group) {
            Entry::Occupied(entry) => return Ok(entry.into_mut()),
            Entry::Vacant(entry) => entry,
        };
        let members = self.form.members(group, document)?;
        let reader = document.reader();
        let names = members
            .iter()
            .map(|member| ExistingNode::read(member, &reader))
            .filter_map(|node| Some((node.name?, node.group)))
            .collect();
        Ok(entry.insert(FieldLevel {
            members,
            names,
            is_changed: false,
        }))
    }

    /// Writes the lists of fields that changed.
    ///
    /// # Errors
    /// Fails when a group cannot be read.
    pub(crate) fn finish(self, document: &mut EditedDocument) -> WriteResult<()> {
        for (group, level) in self.levels {
            if level.is_changed {
                self.form.set_members(group, level.members, document)?;
            }
        }
        Ok(())
    }
}
