//! Changes to a field of an existing document.

use std::collections::BTreeSet;

use pdf_annotation_core::{
    fields::{Field, FieldKind, OptionId, TextMode},
    kind::AnnotationKind,
    models::Annotation,
    pdf_data::AppearanceStreams,
};
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_array::PdfArray, pdf_name::PdfName, pdf_string::PdfString, string_kind::StringKind,
};
use pdf_object_writer::{DictionaryEncoder, ObjectRef, ToPdfEntries};

use crate::{
    annotation_object::AnnotationObject, appearance_frame::OFF_STATE,
    edited_document::EditedDocument, entry_changes::EntryChanges, error::WriteResult,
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
        for widget in widgets {
            if let Some(OnState { option, name }) = OnState::of(widget) {
                before.states.rename(option, name.clone());
                after.states.rename(option, name);
            }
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

    /// Writes the value.
    ///
    /// # Errors
    /// Fails when the value cannot be written or the field cannot be read.
    pub(crate) fn write_value(&self, document: &mut EditedDocument) -> WriteResult<()> {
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
            let hides = !self.is_password() && self.inherits_value(document)?;
            let empty = hides.then(|| PdfString::from(b"", StringKind::Literal));
            changes.put(b"V", empty);
        }
        document.edit_dictionary(self.object(), |field| changes.apply(field))
    }

    /// Whether the field is for passwords, which are not written.
    fn is_password(&self) -> bool {
        matches!(
            &self.after.field.definition.content,
            FieldKind::Text(text) if text.mode == TextMode::Password
        )
    }

    /// Whether a group above the field states a value.
    fn inherits_value(&self, document: &EditedDocument) -> WriteResult<bool> {
        let reader = document.reader();
        let mut node: Dictionary = reader.read_indirect(self.object())?;
        let mut visited = BTreeSet::from([self.object().number]);
        while let Some(ObjectVariant::Reference(group)) = node.get(b"Parent") {
            if !visited.insert(group.number) {
                return Ok(false);
            }
            let Some(group) = reader.optional::<Dictionary>(&node, b"Parent")? else {
                return Ok(false);
            };
            if group.get(b"V").is_some() {
                return Ok(true);
            }
            node = group;
        }
        Ok(false)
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
    /// radio button; `None` when the widget has no appearance for the state.
    pub(crate) fn state_change(&self, widget: &Annotation) -> Option<EntryChanges> {
        let OnState { option, name } = OnState::of(widget)?;
        let states = match &widget.source()?.appearance.as_ref()?.normal {
            Some(AppearanceStreams::States(states)) => states,
            _ => return None,
        };
        if !states.iter().any(|state| state.name == name) {
            return None;
        }
        let state = if self.after.states.is_selected(option) {
            name
        } else {
            PdfName::from_bytes(OFF_STATE)
        };
        let mut changes = EntryChanges::default();
        changes.put(
            b"AS",
            Some(ObjectVariant::name_from_bytes(state.as_bytes())),
        );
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
        document: &mut EditedDocument,
    ) -> WriteResult<Option<ObjectId>> {
        let mut field: Dictionary = document.reader().read_indirect(self.object())?;
        let mut kids = self.widgets(document)?;
        let mut separated = None;
        if field.get(b"Subtype").is_some() {
            let mut own_widget = Dictionary::default();
            for key in WIDGET_ENTRIES {
                if let Some(value) = field.take(key) {
                    own_widget.insert(key, value);
                }
            }
            // The actions may be for the field, for the widget or for both.
            for key in [b"A".as_slice(), b"AA"] {
                if let Some(value) = field.get(key) {
                    own_widget.insert(key, value.clone());
                }
            }
            own_widget.insert(b"Parent", ObjectVariant::Reference(self.object()));
            let id = document.assets.objects.allocate()?;
            document
                .assets
                .objects
                .replace(id, ObjectVariant::Dictionary(own_widget));
            kids.push(ObjectVariant::Reference(id));
            separated = Some(id);
        }
        kids.push(ObjectVariant::Reference(widget.id()));
        field.insert(b"Kids", ObjectVariant::Array(kids.into()));
        document
            .assets
            .objects
            .replace(self.object(), ObjectVariant::Dictionary(field));
        Ok(separated)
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
        let mut kids = self.widgets(document)?;
        kids.retain(|kid| *kid != ObjectVariant::Reference(widget));
        document.edit_dictionary(self.object(), |field| {
            field.insert(b"Kids", ObjectVariant::Array(kids.into()));
        })?;
        document.assets.objects.replace(widget, ObjectVariant::Null);
        Ok(())
    }

    /// The widgets listed by the field.
    fn widgets(&self, document: &EditedDocument) -> WriteResult<Vec<ObjectVariant>> {
        let reader = document.reader();
        let field: Dictionary = reader.read_indirect(self.object())?;
        let kids: Option<PdfArray> = reader.optional(&field, b"Kids")?;
        Ok(kids
            .map(|kids| kids.into_iter().collect())
            .unwrap_or_default())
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
