//! Names of the states of checkboxes and radio buttons.

use std::collections::BTreeSet;

use pdf_annotation_core::{
    fields::{ChoiceOption, FieldKind, OptionId},
    widgets::{OFF_STATE, WidgetBinding},
};
use pdf_object_reader::pdf_name::PdfName;

/// The state in which a checkbox without options is on.
const CHECKED_STATE: &[u8] = b"Yes";

/// The state in which a button is on.
#[derive(Debug, Clone)]
pub(crate) struct ButtonState {
    /// The option that is selected in the state; `None` for a checkbox without options.
    option: Option<OptionId>,
    /// The name of the state.
    pub(crate) name: PdfName,
    /// Whether the field is in the state.
    pub(crate) selected: bool,
}

impl ButtonState {
    /// The name of the state the button is in.
    pub(crate) fn current(&self) -> PdfName {
        if self.selected {
            self.name.clone()
        } else {
            PdfName::from_bytes(OFF_STATE)
        }
    }
}

/// The states of a field displayed by checkboxes or radio buttons.
#[derive(Debug, Clone, Default)]
pub(crate) struct ButtonStates {
    /// The states in which a button is on; none for other fields.
    states: Vec<ButtonState>,
    /// The values the states stand for, when their names do not say.
    pub(crate) export_values: Option<Vec<String>>,
}

impl ButtonStates {
    /// The states of a field of the kind `kind`.
    pub(crate) fn new(kind: &FieldKind) -> Self {
        match kind {
            FieldKind::Checkbox(checkbox) => Self {
                states: vec![ButtonState {
                    option: None,
                    name: PdfName::from_bytes(CHECKED_STATE),
                    selected: checkbox.checked,
                }],
                export_values: None,
            },
            FieldKind::CheckboxGroup(group) => ButtonOptions {
                options: &group.options,
                selected: group.selected,
            }
            .states(),
            FieldKind::Radio(radio) => ButtonOptions {
                options: &radio.options,
                selected: radio.selected,
            }
            .states(),
            _ => Self::default(),
        }
    }

    /// Names the state in which `option` is selected as an existing document does.
    pub(crate) fn rename(&mut self, option: Option<OptionId>, name: PdfName) {
        // The document already states what its own names stand for.
        self.export_values = None;
        let state = self.states.iter_mut().find(|state| state.option == option);
        if let Some(state) = state {
            state.name = name;
        }
    }

    /// The name `value` for the state of `option`, or one that starts with it when another
    /// state has it.
    pub(crate) fn free_name(&self, option: OptionId, value: &str) -> PdfName {
        let others = self
            .states
            .iter()
            .filter(|state| state.option != Some(option));
        let mut name = PdfName::from_bytes(value);
        let mut number = 2_u64;
        while others.clone().any(|other| other.name == name) {
            name = PdfName::from_bytes(format!("{value}_{number}"));
            number = number.saturating_add(1);
        }
        name
    }

    /// The state in which the widget bound by `binding` is on; `None` when the field has no
    /// states.
    pub(crate) fn of(&self, binding: WidgetBinding) -> Option<&ButtonState> {
        let option = binding.option();
        self.states.iter().find(|state| state.option == option)
    }

    /// The name of the field's current state; `None` when it has no states.
    pub(crate) fn current(&self) -> Option<PdfName> {
        let selected = self.states.iter().find(|state| state.selected);
        selected
            .or_else(|| self.states.first())
            .map(ButtonState::current)
    }
}

/// The options of a field, each of which has a button.
struct ButtonOptions<'a> {
    /// The options.
    options: &'a [ChoiceOption],
    /// The selected one.
    selected: Option<OptionId>,
}

impl ButtonOptions<'_> {
    /// One state for each option, named after its export value. If one of those cannot
    /// be a name of its own, all states are numbered instead.
    fn states(&self) -> ButtonStates {
        let mut names = BTreeSet::new();
        let named_by_value = self.options.iter().all(|option| {
            let value = option.export_value.as_bytes();
            let is_plain = !value.is_empty() && value.iter().all(u8::is_ascii_graphic);
            is_plain && value != OFF_STATE && names.insert(value)
        });
        let states = self
            .options
            .iter()
            .enumerate()
            .map(|(index, option)| ButtonState {
                option: Some(option.id),
                name: if named_by_value {
                    PdfName::from_bytes(&option.export_value)
                } else {
                    PdfName::from_bytes(index.to_string())
                },
                selected: self.selected == Some(option.id),
            })
            .collect();
        let export_values = (!named_by_value).then(|| {
            let values = self
                .options
                .iter()
                .map(|option| option.export_value.clone());
            values.collect()
        });
        ButtonStates {
            states,
            export_values,
        }
    }
}
