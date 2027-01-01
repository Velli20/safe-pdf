//! Form fields.

use pdf_annotation_core::{
    fields::{ChoiceOption, Field, FieldKind, ListSelection, OptionId, TextMode},
    pdf_data::WidgetFieldFlags,
};
use pdf_object_reader::{object_id::ObjectId, object_variant::ObjectVariant};
use pdf_object_writer::{
    DictionaryEncoder, ObjectRef, ObjectStore, ObjectWriteResult, TextString, ToPdfEntries,
    ToPdfObject,
};

use crate::{
    annotation_object::AnnotationObject, button_states::ButtonStates,
    field_action_entries::FieldActionEntries, field_value_entries::FieldValueEntries,
};

/// The check mark in Zapf Dingbats.
const CHECK_MARK: &str = "4";
/// The filled circle in Zapf Dingbats.
const RADIO_DOT: &str = "l";

/// A form field with the widgets that display it.
#[derive(Debug)]
pub(crate) struct FieldObject {
    /// The object the field will be written as.
    pub(crate) reference: ObjectRef<FieldObject>,
    /// The field's name, value and constraints.
    pub(crate) field: Field,
    /// The states of its checkboxes or radio buttons.
    pub(crate) states: ButtonStates,
    /// The widget annotations displaying the field.
    pub(crate) widgets: Vec<DisplayingWidget>,
}

/// A widget that displays a field.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DisplayingWidget {
    /// The widget.
    pub(crate) reference: ObjectRef<AnnotationObject>,
    /// The option it displays, if not the whole field.
    pub(crate) option: Option<OptionId>,
}

impl FieldObject {
    /// Creates `field`, displayed by no widget yet, to be written as `reference`.
    pub(crate) fn new(field: Field, reference: ObjectRef<Self>) -> Self {
        Self {
            reference,
            states: ButtonStates::new(&field.definition.content),
            field,
            widgets: Vec::new(),
        }
    }

    /// The caption widgets displaying the field have: that of a push button, or the character
    /// that is the mark of a checkbox or radio button in the font of marks.
    pub(crate) fn caption(&self) -> Option<&str> {
        match &self.field.definition.content {
            FieldKind::Button(button) => Some(&button.caption),
            FieldKind::Checkbox(_) | FieldKind::CheckboxGroup(_) => Some(CHECK_MARK),
            FieldKind::Radio(_) => Some(RADIO_DOT),
            _ => None,
        }
    }

    /// The flags viewers handle the field by.
    pub(crate) fn flags(&self) -> WidgetFieldFlags {
        let definition = &self.field.definition;
        let mut flags = WidgetFieldFlags::empty();
        flags.set(WidgetFieldFlags::READ_ONLY, definition.read_only);
        flags.set(WidgetFieldFlags::REQUIRED, definition.required);
        match &definition.content {
            FieldKind::Text(text) => match text.mode {
                TextMode::SingleLine => {}
                TextMode::Multiline => flags.insert(WidgetFieldFlags::MULTILINE),
                TextMode::Password => flags.insert(WidgetFieldFlags::PASSWORD),
            },
            FieldKind::Radio(radio) => {
                flags.insert(WidgetFieldFlags::RADIO_BUTTON);
                flags.set(WidgetFieldFlags::NO_TOGGLE_TO_OFF, !radio.allow_clear);
                flags.set(
                    WidgetFieldFlags::RADIOS_IN_UNISON,
                    self.has_repeated_options(),
                );
            }
            FieldKind::Button(_) => flags.insert(WidgetFieldFlags::PUSH_BUTTON),
            FieldKind::ComboBox(combo) => {
                flags.insert(WidgetFieldFlags::COMBO_BOX);
                flags.set(WidgetFieldFlags::EDIT, combo.editable);
            }
            FieldKind::ListBox(list) => flags.set(
                WidgetFieldFlags::MULTI_SELECT,
                matches!(list.selection, ListSelection::Multiple(_)),
            ),
            _ => {}
        }
        flags
    }

    /// Whether several widgets display the same option.
    fn has_repeated_options(&self) -> bool {
        self.widgets.iter().enumerate().any(|(index, widget)| {
            let mut before = self.widgets.iter().take(index);
            before.any(|other| other.option == widget.option)
        })
    }

    /// Names the states of the options that no widget in `displayed` has. An existing document
    /// takes the name of a state for the value, unless it lists the values.
    pub(crate) fn name_added_states(&mut self, displayed: &[Option<OptionId>]) {
        let added: Vec<_> = self
            .button_options()
            .iter()
            .filter(|option| !displayed.contains(&Some(option.id)))
            .cloned()
            .collect();
        for option in added {
            let name = self.states.free_name(option.id, &option.export_value);
            self.states.rename(Some(option.id), name);
        }
    }

    /// The options of its checkboxes or radio buttons; none for other fields.
    pub(crate) fn button_options(&self) -> &[ChoiceOption] {
        match &self.field.definition.content {
            FieldKind::CheckboxGroup(group) => &group.options,
            FieldKind::Radio(radio) => &radio.options,
            _ => &[],
        }
    }

    /// The type of the field, its value and what the value is chosen from.
    pub(crate) fn value_entries(&self) -> FieldValueEntries<'_> {
        FieldValueEntries {
            kind: &self.field.definition.content,
            states: &self.states,
        }
    }
}

/// The place of a new field or group in the hierarchy of the form.
pub(crate) struct FieldPlace<'a> {
    /// The part of its full name that the groups above do not state.
    pub(crate) name: &'a str,
    /// The group it is in.
    pub(crate) group: Option<ObjectId>,
}

impl ToPdfEntries for FieldPlace<'_> {
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        dictionary.entry(b"T", &TextString(self.name))?;
        dictionary.optional(b"Parent", self.group)
    }
}

/// A field in its place in the hierarchy of the form.
pub(crate) struct PlacedField<'a> {
    /// The field.
    pub(crate) object: &'a FieldObject,
    /// Where it is in the form.
    pub(crate) place: FieldPlace<'a>,
}

impl ToPdfObject for PlacedField<'_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let definition = &self.object.field.definition;
        let widgets: Vec<_> = self
            .object
            .widgets
            .iter()
            .map(|widget| widget.reference)
            .collect();

        let mut dictionary = DictionaryEncoder::new(objects);
        self.place.describe(&mut dictionary)?;
        if !definition.label.is_empty() && definition.label != definition.name {
            dictionary.entry(b"TU", &TextString(&definition.label))?;
        }
        let flags = self.object.flags();
        if !flags.is_empty() {
            dictionary.entry(b"Ff", &i64::from(flags.bits()))?;
        }
        self.object.value_entries().describe(&mut dictionary)?;
        let actions = FieldActionEntries {
            behavior: &definition.behavior,
        };
        if !actions.is_empty() {
            dictionary.entry(b"AA", &actions)?;
        }
        dictionary.entry(b"Kids", widgets.as_slice())?;
        Ok(dictionary.finish())
    }
}
