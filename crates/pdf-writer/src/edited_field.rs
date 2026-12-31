//! Changes to a field of an existing document.

use pdf_annotation_core::{
    fields::{Field, FieldKind, OptionId, TextMode},
    kind::AnnotationKind,
    models::Annotation,
    pdf_data::WidgetFieldFlags,
    widgets::WidgetBinding,
};
use pdf_document_edit::{
    edited_objects::EditedObjects,
    entry_changes::EntryChanges,
    field_ancestry::FieldAncestry,
    stored_field::{NAME_SEPARATOR, StoredField},
};
use pdf_object_reader::{
    ObjectReader, dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_array::PdfArray, pdf_name::PdfName, pdf_string::PdfString, string_kind::StringKind,
};
use pdf_object_writer::{DictionaryEncoder, ObjectRef, TextString, ToPdfEntries, ToPdfObject};

use crate::{
    annotation_object::AnnotationObject,
    edited_document::EditedDocument,
    error::{WriteError, WriteResult},
    field_action_entries::FieldActionEntries,
    field_object::FieldObject,
};

/// The entries of a dictionary that is both a field and its only widget which belong to the
/// widget. Entries that either could have are not among them.
const WIDGET_ENTRIES: [&[u8]; 16] = [
    b"Type",
    b"Subtype",
    b"Rect",
    b"P",
    b"NM",
    b"M",
    b"F",
    b"AP",
    b"AS",
    b"Border",
    b"BS",
    b"C",
    b"H",
    b"MK",
    b"OC",
    b"StructParent",
];

/// The entries that hold the value of a field.
const VALUE_ENTRIES: [&[u8]; 3] = [b"V", b"I", b"RV"];

/// The keys of the additional actions that belong to a field rather than to its widget.
const FIELD_ACTIONS: [&[u8]; 4] = [b"K", b"F", b"V", b"C"];

/// A field, before and after it was edited.
pub(crate) struct EditedField {
    /// The field as it was read.
    before: FieldObject,
    /// The field now.
    pub(crate) after: FieldObject,
}

impl EditedField {
    /// Describes the field held by `object`, which `widgets` displayed when the document was
    /// read.
    pub(crate) fn new<'widget>(
        object: ObjectId,
        before: &Field,
        after: &Field,
        widgets: impl Iterator<Item = &'widget Annotation>,
    ) -> Self {
        let reference = ObjectRef::from_id(object);
        let mut before = FieldObject::new(before.clone(), reference);
        let mut after = FieldObject::new(after.clone(), reference);
        let mut displayed = Vec::new();
        for widget in widgets {
            if let Some(OnState { option, name }) = OnState::of(widget) {
                before.states.rename(option, name.clone());
                after.states.rename(option, name);
                displayed.push(option);
            }
        }
        if !displayed.is_empty() {
            after.name_added_states(&displayed);
        }
        Self { before, after }
    }

    /// The object holding the field.
    fn object(&self) -> ObjectId {
        self.after.reference.id()
    }

    /// Whether the field has another value than before.
    pub(crate) fn has_new_value(&self) -> bool {
        self.before.field.definition.content != self.after.field.definition.content
    }

    /// The changes to the value and to what it is chosen from.
    fn value_changes(&self, document: &mut EditedDocument) -> WriteResult<EntryChanges> {
        if !self.has_new_value() {
            return Ok(EntryChanges::default());
        }
        let objects = &mut document.assets.objects;
        let mut before = DictionaryEncoder::new(objects);
        self.before.value_entries().describe(&mut before)?;
        let before = before.into_dictionary();
        let mut after = DictionaryEncoder::new(objects);
        self.after.value_entries().describe(&mut after)?;
        let after = after.into_dictionary();
        let mut changes = EntryChanges::between(&before, &after);
        // Formatted text would still show the old value.
        changes.put(b"RV", None);
        if after.get(b"V").is_none() {
            // An empty value hides the one a group above may state for all its fields.
            let hides = !self.is_password() && self.inherits(b"V", document)?;
            let empty = hides.then(|| PdfString::from(b"", StringKind::Literal));
            changes.put(b"V", empty);
        }
        if after.get(b"MaxLen").is_none()
            && before.get(b"MaxLen").is_some()
            && self.inherits(b"MaxLen", document)?
        {
            let name = self.after.field.definition.name.clone();
            return Err(WriteError::InheritedFieldEntry(name));
        }
        Ok(changes)
    }

    /// Writes what is new in the definition, except for the name. What the model does not
    /// represent stays.
    ///
    /// # Errors
    /// Fails when the field cannot be read, a value cannot be written, or a group above states
    /// a limit that the field is to lose.
    pub(crate) fn write_definition(&self, document: &mut EditedDocument) -> WriteResult<()> {
        let mut changes = self.value_changes(document)?;
        let (before, after) = (&self.before.field.definition, &self.after.field.definition);
        if let Some(flags) = self.changed_flags(document)? {
            changes.put(b"Ff", Some(ObjectVariant::Integer(flags)));
        }
        if before.label != after.label {
            let own_name = after.name.rsplit(NAME_SEPARATOR).next();
            let is_name = after.label == after.name || own_name == Some(after.label.as_str());
            let is_stated = !after.label.is_empty() && !is_name;
            let label = is_stated.then_some(TextString(&after.label));
            let label = label.map(|label| label.to_pdf_object(&mut document.assets.objects));
            changes.put(b"TU", label.transpose()?);
        }
        let actions = FieldActionEntries {
            behavior: &after.behavior,
        };
        let actions = actions.changes(&before.behavior, &mut document.assets.objects)?;
        self.clear_widgets(&changes, &actions, document)?;
        self.change_actions(self.object(), actions, document)?;
        if changes.is_empty() {
            return Ok(());
        }
        document.edit_dictionary(self.object(), |field| changes.apply(field))
    }

    /// The flags with the changed ones among those the model represents; `None` when they stay
    /// as they are.
    fn changed_flags(&self, document: &EditedDocument) -> WriteResult<Option<i64>> {
        let (before, after) = (self.before.flags(), self.after.flags());
        let mut changed = before ^ after;
        // Only a limited line of text can be spread over cells.
        let is_spread = match &self.after.field.definition.content {
            FieldKind::Text(text) => text.mode == TextMode::SingleLine && text.max_length.is_some(),
            _ => true,
        };
        if !is_spread {
            changed.insert(WidgetFieldFlags::COMB);
        }
        if changed.is_empty() {
            return Ok(None);
        }
        let reader = document.reader();
        let field = StoredField::read(self.object(), &reader)?;
        let own: Option<i64> = reader.lenient(&field.entries, b"Ff");
        let inherited = || {
            FieldAncestry::above(&field.entries, &reader)
                .find_map(|group| reader.lenient(&group.entries, b"Ff"))
        };
        let stated = own.or_else(inherited).unwrap_or_default();
        let (changed, after) = (i64::from(changed.bits()), i64::from(after.bits()));
        let flags = (stated & !changed) | (after & changed);
        Ok((flags != stated).then_some(flags))
    }

    /// Removes what `changes` and `actions` change from the widgets that are objects of their
    /// own, which may repeat what the field states.
    fn clear_widgets(
        &self,
        changes: &EntryChanges,
        actions: &EntryChanges,
        document: &mut EditedDocument,
    ) -> WriteResult<()> {
        let reader = document.reader();
        let field = StoredField::read(self.object(), &reader)?;
        let widgets: Vec<_> = field
            .kids(&reader)?
            .iter()
            .filter_map(|kid| StoredField::from_member(kid, &reader).ok())
            .filter(|kid| !kid.is_named())
            .collect();
        drop(reader);
        for mut widget in widgets {
            let Some(object) = widget.object else {
                continue;
            };
            let mut is_changed = false;
            for key in changes.keys() {
                is_changed |= widget.entries.take(key).is_some();
            }
            if is_changed {
                let entries = ObjectVariant::Dictionary(widget.entries);
                document.assets.objects.replace(object, entries);
            }
            let mut removed = EntryChanges::default();
            for key in actions.keys() {
                removed.put(key, None);
            }
            self.change_actions(object, removed, document)?;
        }
        Ok(())
    }

    /// Makes `changes` in the additional actions of `object`, this field or one of its widgets.
    fn change_actions(
        &self,
        object: ObjectId,
        changes: EntryChanges,
        document: &mut EditedDocument,
    ) -> WriteResult<()> {
        let reader = document.reader();
        let entries: Dictionary = reader.read_indirect(object)?;
        let before: Option<Dictionary> = reader.lenient(&entries, b"AA");
        drop(reader);
        let mut after = before.clone().unwrap_or_default();
        changes.apply(&mut after);
        if before.unwrap_or_default() == after {
            return Ok(());
        }
        document.edit_dictionary(object, |entries| {
            if after.is_empty() {
                entries.take(b"AA");
            } else {
                entries.insert(b"AA", ObjectVariant::Dictionary(after));
            }
        })
    }

    /// Whether the field is for passwords, which are not written.
    fn is_password(&self) -> bool {
        matches!(
            &self.after.field.definition.content,
            FieldKind::Text(text) if text.mode == TextMode::Password
        )
    }

    /// Whether a group above the field states the entry `key`.
    fn inherits(&self, key: &[u8], document: &EditedDocument) -> WriteResult<bool> {
        let reader = document.reader();
        let field = StoredField::read(self.object(), &reader)?;
        let mut groups = FieldAncestry::above(&field.entries, &reader);
        Ok(groups.any(|group| group.entries.get(key).is_some()))
    }

    /// Removes the value from the existing widget `widget`, which may repeat the one of the
    /// field.
    ///
    /// # Errors
    /// Fails when the widget cannot be read.
    pub(crate) fn clear_widget_value(
        &self,
        widget: ObjectId,
        document: &mut EditedDocument,
    ) -> WriteResult<()> {
        if widget == self.object() {
            return Ok(());
        }
        document.edit_dictionary(widget, |widget| {
            for key in VALUE_ENTRIES {
                widget.take(key);
            }
        })
    }

    /// The change that shows the state of the field in `widget`, an existing checkbox or
    /// radio button bound by `binding`; `None` when the widget has no appearance for the state.
    pub(crate) fn state_change(
        &self,
        widget: &Annotation,
        binding: WidgetBinding,
    ) -> Option<EntryChanges> {
        let state = self.after.states.of(binding)?;
        if !widget.source()?.normal_streams()?.has_state(&state.name) {
            return None;
        }
        let current = ObjectVariant::name_from_bytes(state.current().as_bytes());
        let mut changes = EntryChanges::default();
        changes.put(b"AS", Some(current));
        Some(changes)
    }

    /// Lists `widget` as displaying the field. If the field is its own only widget, that
    /// becomes an object of its own, which this returns.
    ///
    /// # Errors
    /// Fails when the field cannot be read or no object numbers are left.
    pub(crate) fn add_widget(
        &self,
        widget: ObjectRef<AnnotationObject>,
        option: Option<OptionId>,
        document: &mut EditedDocument,
    ) -> WriteResult<Option<ObjectId>> {
        let reader = document.reader();
        let mut field = StoredField::read(self.object(), &reader)?;
        let mut kids: Vec<_> = field.kids(&reader)?.into_iter().collect();
        let actions: Option<Dictionary> = reader.lenient(&field.entries, b"AA");
        let exported = self.export_values(&field, &reader);
        drop(reader);
        let mut separated = None;
        if field.entries.get(b"Subtype").is_some() {
            let mut own_widget = StoredField::default();
            for key in WIDGET_ENTRIES {
                if let Some(value) = field.entries.take(key) {
                    own_widget.entries.insert(key, value);
                }
            }
            // The action may be for the field, for the widget or for both.
            if let Some(action) = field.entries.get(b"A") {
                own_widget.entries.insert(b"A", action.clone());
            }
            if let Some(mut widget_actions) = actions {
                let mut field_actions = Dictionary::default();
                for key in FIELD_ACTIONS {
                    if let Some(action) = widget_actions.take(key) {
                        field_actions.insert(key, action);
                    }
                }
                field.entries.take(b"AA");
                if !field_actions.is_empty() {
                    let actions = ObjectVariant::Dictionary(field_actions);
                    field.entries.insert(b"AA", actions);
                }
                if !widget_actions.is_empty() {
                    let actions = ObjectVariant::Dictionary(widget_actions);
                    own_widget.entries.insert(b"AA", actions);
                }
            }
            own_widget.set_parent(Some(self.object()));
            let id = document.assets.objects.allocate()?;
            document
                .assets
                .objects
                .replace(id, ObjectVariant::Dictionary(own_widget.entries));
            kids.push(ObjectVariant::Reference(id));
            separated = Some(id);
        }
        if let Some(mut exported) = exported {
            let mut options = self.after.button_options().iter();
            let shown = options.find(|shown| Some(shown.id) == option);
            let value = shown.map_or("", |shown| shown.export_value.as_str());
            exported.resize(kids.len(), ObjectVariant::Null);
            exported.push(TextString(value).to_pdf_object(&mut document.assets.objects)?);
            field
                .entries
                .insert(b"Opt", ObjectVariant::Array(exported.into()));
        }
        kids.push(ObjectVariant::Reference(widget.id()));
        field.set_kids(kids.into());
        document
            .assets
            .objects
            .replace(self.object(), ObjectVariant::Dictionary(field.entries));
        Ok(separated)
    }

    /// The values of the checkboxes or radio buttons in the order of the widgets, if `field`,
    /// which this is, or a group above lists them.
    fn export_values(
        &self,
        field: &StoredField,
        reader: &ObjectReader<EditedObjects<'_>>,
    ) -> Option<Vec<ObjectVariant>> {
        if self.after.button_options().is_empty() {
            return None;
        }
        let own: Option<PdfArray> = reader.lenient(&field.entries, b"Opt");
        let inherited = || {
            FieldAncestry::above(&field.entries, reader)
                .find_map(|group| reader.lenient(&group.entries, b"Opt"))
        };
        let values = own.or_else(inherited)?;
        Some(values.into_iter().collect())
    }

    /// Removes the deleted widget `widget` from the field, which stays.
    ///
    /// # Errors
    /// Fails when the field cannot be read.
    pub(crate) fn remove_widget(
        &self,
        widget: ObjectId,
        document: &mut EditedDocument,
    ) -> WriteResult<()> {
        if widget == self.object() {
            return document.edit_dictionary(widget, |field| {
                for key in WIDGET_ENTRIES {
                    field.take(key);
                }
            });
        }
        let reader = document.reader();
        let mut field = StoredField::read(self.object(), &reader)?;
        let widget_reference = ObjectVariant::Reference(widget);
        let mut kids: Vec<_> = field.kids(&reader)?.into_iter().collect();
        let exported = self.export_values(&field, &reader);
        drop(reader);
        if let Some(mut exported) = exported
            && let Some(index) = kids.iter().position(|kid| *kid == widget_reference)
            && index < exported.len()
        {
            exported.remove(index);
            field
                .entries
                .insert(b"Opt", ObjectVariant::Array(exported.into()));
        }
        kids.retain(|kid| *kid != widget_reference);
        field.set_kids(kids.into());
        document
            .assets
            .objects
            .replace(self.object(), ObjectVariant::Dictionary(field.entries));
        document.assets.objects.replace(widget, ObjectVariant::Null);
        Ok(())
    }
}

/// The state in which an existing checkbox or radio button is on.
struct OnState {
    /// The option that is selected in the state.
    option: Option<OptionId>,
    /// The name of the state.
    name: PdfName,
}

impl OnState {
    /// The state of `widget`; `None` for one that has no states.
    fn of(widget: &Annotation) -> Option<Self> {
        let AnnotationKind::Widget(binding) = &widget.content.payload else {
            return None;
        };
        let option = binding.option();
        option?;
        let name = widget.source()?.button_on_state().ok()?;
        Some(Self {
            option,
            name: PdfName::from_bytes(name),
        })
    }
}
