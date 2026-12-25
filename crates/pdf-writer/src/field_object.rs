//! Form fields.

use pdf_annotation_core::{
    fields::{ChoiceOption, ComboValue, Field, FieldKind, ListSelection, OptionId, TextMode},
    pdf_data::{WidgetFieldFlags, WidgetFieldValue},
};
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
};

use crate::{
    annotation_object::AnnotationObject,
    button_states::ButtonStates,
    dictionary_encoder::DictionaryEncoder,
    error::{WriteError, WriteResult},
    object_ref::ObjectRef,
    object_store::ObjectStore,
    to_pdf_object::{ByteString, TextString, ToPdfObject},
};

/// The check mark in Zapf Dingbats.
const CHECK_MARK: &str = "4";
/// The filled circle in Zapf Dingbats.
const RADIO_DOT: &str = "l";

/// A form field with the widgets that display it.
#[derive(Debug)]
pub struct FieldObject {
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
    fn flags(&self) -> WidgetFieldFlags {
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

    /// The entries for the type of the field, its value and what the value is chosen from.
    ///
    /// # Errors
    /// Fails when the value cannot be written.
    pub(crate) fn value_entries(&self, objects: &mut ObjectStore) -> WriteResult<Dictionary> {
        let mut dictionary = DictionaryEncoder::new(objects);
        self.describe_value(&mut dictionary)?;
        Ok(dictionary.into_dictionary())
    }

    /// Adds the type of the field, its value and what the value is chosen from.
    fn describe_value(&self, dictionary: &mut DictionaryEncoder<'_>) -> WriteResult<()> {
        match &self.field.definition.content {
            FieldKind::Text(text) => {
                dictionary.name(b"FT", b"Tx");
                dictionary.optional(b"MaxLen", text.max_length.map(i64::from).as_ref())?;
                // Anyone could read a password from the file.
                if text.mode == TextMode::Password || text.value.is_empty() {
                    return Ok(());
                }
                dictionary.entry(b"V", &TextString(&text.value))
            }
            FieldKind::Checkbox(_) | FieldKind::CheckboxGroup(_) | FieldKind::Radio(_) => {
                dictionary.name(b"FT", b"Btn");
                dictionary.optional(b"V", self.states.current().as_ref())?;
                let Some(values) = &self.states.export_values else {
                    return Ok(());
                };
                let values: Vec<_> = values.iter().map(|value| TextString(value)).collect();
                dictionary.entry(b"Opt", values.as_slice())
            }
            FieldKind::Button(_) => {
                dictionary.name(b"FT", b"Btn");
                Ok(())
            }
            FieldKind::ListBox(list) => {
                dictionary.name(b"FT", b"Ch");
                let choice = Choice::new(&list.options, list.selection.selected());
                choice.describe(dictionary)?;
                match &list.selection {
                    ListSelection::Single(_) => {
                        dictionary.optional(b"V", choice.selected_values().first())
                    }
                    ListSelection::Multiple(_) => {
                        dictionary.entry(b"V", choice.selected_values().as_slice())
                    }
                }
            }
            FieldKind::ComboBox(combo) => {
                dictionary.name(b"FT", b"Ch");
                let selected = combo.selected_option().map(|option| option.id);
                let choice = Choice::new(&combo.options, selected.as_slice());
                choice.describe(dictionary)?;
                match &combo.value {
                    ComboValue::Text(text) => dictionary.entry(b"V", &TextString(text)),
                    ComboValue::Option(_) => {
                        dictionary.optional(b"V", choice.selected_values().first())
                    }
                    ComboValue::Empty => Ok(()),
                }
            }
            FieldKind::Unsupported(field) => {
                dictionary.name(b"FT", &field.field_type);
                dictionary.optional(b"V", field.value.as_ref())
            }
            _ => Err(WriteError::IncompleteFieldValue),
        }
    }
}

/// The options of a choice field with the selected ones.
struct Choice<'a> {
    /// All options.
    options: &'a [ChoiceOption],
    /// The selected options with their positions, in ascending order.
    selected: Vec<SelectedOption<'a>>,
}

/// A selected option.
struct SelectedOption<'a> {
    /// Its position among all options.
    index: usize,
    /// The option.
    option: &'a ChoiceOption,
}

impl<'a> Choice<'a> {
    /// The options `options`, of which those in `selected` are selected.
    fn new(options: &'a [ChoiceOption], selected: &[OptionId]) -> Self {
        let selected = options
            .iter()
            .enumerate()
            .filter(|(_, option)| selected.contains(&option.id))
            .map(|(index, option)| SelectedOption { index, option })
            .collect();
        Self { options, selected }
    }

    /// The values of the selected options.
    fn selected_values(&self) -> Vec<TextString<'a>> {
        self.selected
            .iter()
            .map(|selected| TextString(&selected.option.export_value))
            .collect()
    }

    /// Adds the options and the positions of the selected ones, which tell apart options with
    /// equal values.
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> WriteResult<()> {
        let options: Vec<_> = self.options.iter().map(OptionEntry).collect();
        dictionary.entry(b"Opt", options.as_slice())?;
        if self.selected.is_empty() {
            return Ok(());
        }
        let positions = self
            .selected
            .iter()
            .map(|selected| i64::try_from(selected.index))
            .collect::<Result<Vec<_>, _>>()?;
        dictionary.entry(b"I", positions.as_slice())
    }
}

/// An option as its value, followed by its label if that is another text.
struct OptionEntry<'a>(&'a ChoiceOption);

impl ToPdfObject for OptionEntry<'_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let value = TextString(&self.0.export_value);
        let label = TextString(&self.0.label);
        if value == label {
            return value.to_pdf_object(objects);
        }
        [value, label].as_slice().to_pdf_object(objects)
    }
}

impl ToPdfObject for WidgetFieldValue {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        match self {
            Self::Bytes(bytes) => ByteString(bytes).to_pdf_object(objects),
            Self::Array(values) => values.as_slice().to_pdf_object(objects),
            Self::Null => Ok(ObjectVariant::Null),
            Self::Dictionary => Err(WriteError::IncompleteFieldValue),
        }
    }
}

/// A field in its place in the hierarchy of the form.
pub(crate) struct PlacedField<'a> {
    /// The field.
    pub(crate) object: &'a FieldObject,
    /// The part of its full name that the groups above do not state.
    pub(crate) name: &'a str,
    /// The group the field is in.
    pub(crate) group: Option<ObjectId>,
}

impl ToPdfObject for PlacedField<'_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let definition = &self.object.field.definition;
        let widgets: Vec<_> = self
            .object
            .widgets
            .iter()
            .map(|widget| widget.reference)
            .collect();

        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.entry(b"T", &TextString(self.name))?;
        if !definition.label.is_empty() && definition.label != definition.name {
            dictionary.entry(b"TU", &TextString(&definition.label))?;
        }
        if let Some(group) = self.group {
            dictionary.object(b"Parent", ObjectVariant::Reference(group));
        }
        let flags = self.object.flags();
        if !flags.is_empty() {
            dictionary.entry(b"Ff", &i64::from(flags.bits()))?;
        }
        self.object.describe_value(&mut dictionary)?;
        dictionary.entry(b"Kids", widgets.as_slice())?;
        Ok(dictionary.finish())
    }
}
