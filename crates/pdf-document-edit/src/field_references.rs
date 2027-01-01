//! Actions that refer to form fields by their names.

use std::collections::BTreeSet;

use pdf_annotation_core::field_scripts::ScriptText;
use pdf_object_reader::{
    ObjectReader, dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_array::PdfArray, pdf_name::PdfName, text_string,
};
use pdf_object_writer::{TextString, ToPdfObject};

use crate::{
    edited_objects::EditedObjects, error::DocumentEditResult, field_renaming::RenamedFieldObject,
    object_editor::ObjectEditor, stored_field::NAME_SEPARATOR,
};

/// Makes actions follow the new names of fields, wherever they are in a document.
pub struct FieldReferences<'a> {
    /// The fields.
    renamed: &'a [RenamedFieldObject],
    /// The old names that scripts mention, which stay as they are.
    in_scripts: BTreeSet<String>,
}

impl<'a> FieldReferences<'a> {
    /// Updates the actions in `document` that submit, reset and hide the fields in `renamed`.
    /// Returns the old names that scripts still use, which nothing can be done about.
    ///
    /// # Errors
    /// Fails when a name cannot be written.
    pub fn update(
        renamed: &'a [RenamedFieldObject],
        document: &mut ObjectEditor<'_>,
    ) -> DocumentEditResult<BTreeSet<String>> {
        let mut references = Self {
            renamed,
            in_scripts: BTreeSet::new(),
        };
        for number in document.objects().numbers() {
            let reader = document.reader();
            let object = document.objects().get(number);
            let updated = object.and_then(|object| references.updated(object, &reader));
            drop(reader);
            if let Some(updated) = updated {
                let written = updated.write(document)?;
                document.changed.replace(ObjectId::new(number, 0), written);
            }
        }
        Ok(references.in_scripts)
    }

    /// `object` with the new names, or `None` when nothing in it changes. What it refers to is
    /// an object of its own.
    fn updated(
        &mut self,
        object: &ObjectVariant,
        reader: &ObjectReader<EditedObjects<'_>>,
    ) -> Option<UpdatedObject> {
        match object {
            ObjectVariant::Array(elements) => {
                let mut changed = Vec::new();
                for (index, element) in elements.iter().enumerate() {
                    if let Some(value) = self.updated(element, reader) {
                        changed.push(UpdatedElement { index, value });
                    }
                }
                (!changed.is_empty()).then(|| UpdatedObject::Array {
                    elements: elements.clone(),
                    changed,
                })
            }
            ObjectVariant::Dictionary(entries) => {
                let mut changed = Vec::new();
                let action = self.updated_action(entries, reader);
                for (key, value) in entries.iter() {
                    if action.as_ref().is_some_and(|action| action.key == key) {
                        continue;
                    }
                    if let Some(value) = self.updated(value, reader) {
                        let key = PdfName::from_bytes(key);
                        changed.push(UpdatedEntry { key, value });
                    }
                }
                changed.extend(action.map(|action| UpdatedEntry {
                    key: PdfName::from_bytes(action.key),
                    value: UpdatedObject::Names(action.names),
                }));
                (!changed.is_empty()).then(|| UpdatedObject::Dictionary {
                    entries: entries.clone(),
                    changed,
                })
            }
            _ => None,
        }
    }

    /// The new names in the action with the entries `entries`, if it is one and they change.
    fn updated_action(
        &mut self,
        entries: &Dictionary,
        reader: &ObjectReader<EditedObjects<'_>>,
    ) -> Option<UpdatedAction> {
        let kind: PdfName = reader.lenient(entries, b"S")?;
        let key: &'static [u8] = match kind.as_bytes() {
            b"SubmitForm" | b"ResetForm" => b"Fields",
            b"Hide" => b"T",
            b"JavaScript" => {
                self.note_script(entries, reader);
                return None;
            }
            _ => return None,
        };
        let listed = entries.get(key)?;
        let listed = match reader.read::<PdfArray>(listed) {
            Ok(listed) => listed.into_iter().collect(),
            Err(_) => vec![listed.clone()],
        };
        let names = self.updated_names(listed, reader)?;
        Some(UpdatedAction { key, names })
    }

    /// The list `listed` with the new names; `None` when it has none of the old ones.
    fn updated_names(
        &self,
        listed: Vec<ObjectVariant>,
        reader: &ObjectReader<EditedObjects<'_>>,
    ) -> Option<Vec<ListedField>> {
        let read = |field: &ObjectVariant| reader.read::<String>(field).ok();
        let before: Vec<_> = listed.iter().map(read).collect();
        let covers = |listed: &str, name: &str| {
            let rest = name.strip_prefix(listed);
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(NAME_SEPARATOR))
        };
        let mut names: Vec<_> = before
            .iter()
            .zip(listed)
            .map(|(name, field)| {
                let mut renamed = self.renamed.iter();
                match renamed.find(|renamed| name.as_ref() == Some(&renamed.from)) {
                    Some(renamed) => ListedField::Name(renamed.to.clone()),
                    None => ListedField::Kept(field),
                }
            })
            .collect();
        let mut is_changed = names
            .iter()
            .any(|field| matches!(field, ListedField::Name(_)));
        for renamed in self.renamed {
            // The name of a group stands for the fields in it, which the field may leave.
            let mut groups = before.iter().flatten();
            let is_in_group =
                groups.any(|name| *name != renamed.from && covers(name, &renamed.from));
            let mut groups = before.iter().flatten();
            if is_in_group && !groups.any(|name| covers(name, &renamed.to)) {
                names.push(ListedField::Name(renamed.to.clone()));
                is_changed = true;
            }
        }
        is_changed.then_some(names)
    }

    /// Notes the old names that the script of the action `entries` mentions.
    fn note_script(&mut self, entries: &Dictionary, reader: &ObjectReader<EditedObjects<'_>>) {
        let Some(script) = reader.lenient::<ScriptText>(entries, b"JS") else {
            return;
        };
        let text = text_string::decode(&script.0).unwrap_or_default();
        let mentioned = self
            .renamed
            .iter()
            .filter(|renamed| Self::mentions(&text, &renamed.from));
        self.in_scripts
            .extend(mentioned.map(|renamed| renamed.from.clone()));
    }

    /// Whether `script` has the name `name` in a string, on its own, in a list or as a group.
    fn mentions(script: &str, name: &str) -> bool {
        let is_quote = |character: char| matches!(character, '"' | '\'');
        script.match_indices(name).any(|(start, _)| {
            let end = start.saturating_add(name.len());
            let before = script
                .get(..start)
                .and_then(|text| text.chars().next_back());
            let after = script.get(end..).and_then(|text| text.chars().next());
            let (Some(before), Some(after)) = (before, after) else {
                return false;
            };
            let starts = is_quote(before) || matches!(before, ',' | ' ' | NAME_SEPARATOR);
            let ends = is_quote(after) || matches!(after, ',' | ' ' | NAME_SEPARATOR);
            starts && ends && (is_quote(before) || is_quote(after) || after == ',')
        })
    }
}

/// The names that an action states now.
struct UpdatedAction {
    /// The entry with the names.
    key: &'static [u8],
    /// The names.
    names: Vec<ListedField>,
}

/// An element of a list of fields.
enum ListedField {
    /// The new name of a field.
    Name(String),
    /// An element that stays.
    Kept(ObjectVariant),
}

/// An element of an array that changes.
struct UpdatedElement {
    /// Its index.
    index: usize,
    /// Its new value.
    value: UpdatedObject,
}

/// An entry of a dictionary that changes.
struct UpdatedEntry {
    /// Its key.
    key: PdfName,
    /// Its new value.
    value: UpdatedObject,
}

/// An object with new names in it.
enum UpdatedObject {
    /// An array.
    Array {
        /// The elements as they were.
        elements: PdfArray,
        /// Those that change.
        changed: Vec<UpdatedElement>,
    },
    /// A dictionary.
    Dictionary {
        /// The entries as they were.
        entries: Dictionary,
        /// Those that change.
        changed: Vec<UpdatedEntry>,
    },
    /// The names in an action.
    Names(Vec<ListedField>),
}

impl UpdatedObject {
    /// The object as it is written.
    fn write(self, document: &mut ObjectEditor<'_>) -> DocumentEditResult<ObjectVariant> {
        Ok(match self {
            Self::Array { elements, changed } => {
                let mut elements: Vec<_> = elements.into_iter().collect();
                for UpdatedElement { index, value } in changed {
                    let value = value.write(document)?;
                    if let Some(element) = elements.get_mut(index) {
                        *element = value;
                    }
                }
                ObjectVariant::Array(elements.into())
            }
            Self::Dictionary {
                mut entries,
                changed,
            } => {
                for UpdatedEntry { key, value } in changed {
                    let value = value.write(document)?;
                    entries.insert(key, value);
                }
                ObjectVariant::Dictionary(entries)
            }
            Self::Names(names) => {
                let mut written = Vec::with_capacity(names.len());
                for name in names {
                    written.push(match name {
                        ListedField::Name(name) => {
                            TextString(&name).to_pdf_object(document.changed)?
                        }
                        ListedField::Kept(field) => field,
                    });
                }
                ObjectVariant::Array(written.into())
            }
        })
    }
}
