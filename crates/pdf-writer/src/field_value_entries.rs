//! The values of form fields.

use pdf_annotation_core::{
    encode_error::AnnotationEncodeError,
    fields::{ChoiceOption, ComboValue, FieldKind, ListSelection, OptionId, TextMode},
};
use pdf_object_reader::object_variant::ObjectVariant;
use pdf_object_writer::{
    DictionaryEncoder, ObjectStore, ObjectWriteResult, TextString, ToPdfEntries, ToPdfObject,
};

use crate::button_states::ButtonStates;

/// The entries for the type of a field, its value and what the value is chosen from.
pub(crate) struct FieldValueEntries<'a> {
    /// The type and value.
    pub(crate) kind: &'a FieldKind,
    /// The states of the field's checkboxes or radio buttons.
    pub(crate) states: &'a ButtonStates,
}

impl ToPdfEntries for FieldValueEntries<'_> {
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        match self.kind {
            FieldKind::Text(text) => {
                dictionary.name(b"FT", b"Tx");
                dictionary.optional(b"MaxLen", text.max_length.map(i64::from))?;
                // Anyone could read a password from the file.
                if text.mode == TextMode::Password || text.value.is_empty() {
                    return Ok(());
                }
                dictionary.entry(b"V", &TextString(&text.value))
            }
            FieldKind::Checkbox(_) | FieldKind::CheckboxGroup(_) | FieldKind::Radio(_) => {
                dictionary.name(b"FT", b"Btn");
                dictionary.optional(b"V", self.states.current())?;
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
            _ => Err(AnnotationEncodeError::IncompleteFieldValue.into()),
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
}

/// The options and the positions of the selected ones, which tell apart options with equal
/// values.
impl ToPdfEntries for Choice<'_> {
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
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
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let value = TextString(&self.0.export_value);
        let label = TextString(&self.0.label);
        if value == label {
            return value.to_pdf_object(objects);
        }
        [value, label].as_slice().to_pdf_object(objects)
    }
}
