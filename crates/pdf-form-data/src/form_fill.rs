//! Filling values into a document.

use std::collections::{BTreeMap, BTreeSet};

use pdf_annotation_core::{
    AnnotationCommandRequest, AnnotationLayerError, AnnotationLayerResult, AnnotationOverlay,
    AnnotationReceipt,
    commands::{AnnotationCommand, Operation},
    events::Change,
    fields::{ChoiceOption, ComboValue, Field, FieldId, FieldKind, ListSelection, OptionId},
    widgets::OFF_STATE,
};

use crate::form_data::{FormData, FormDataField, FormDataValue};

/// What filling in form data did.
#[derive(Debug, Default)]
pub struct FormFillReport {
    /// The fields that got another value, including those calculated from others.
    pub changed: Vec<FieldId>,
    /// The values that were not filled in.
    pub rejected: Vec<RejectedValue>,
}

/// A value that was not filled in.
#[derive(Debug)]
pub struct RejectedValue {
    /// The full name that the data gives.
    pub name: String,
    /// Why it was not.
    pub reason: RejectionReason,
}

/// Why a value cannot be filled in.
#[derive(Debug, thiserror::Error)]
pub enum RejectionReason {
    /// The document has no field with the name.
    #[error("the document has no such field")]
    UnknownField,
    /// The field has no value that can be set, or not several ones.
    #[error("the field cannot have such a value")]
    UnsuitableValue,
    /// The field does not have the option.
    #[error("the field has no option {0:?}")]
    UnknownOption(String),
    /// The field does not take the value, for instance because it is read-only or the text is
    /// too long.
    #[error("the field does not accept the value: {0}")]
    NotAccepted(#[source] AnnotationLayerError),
}

impl FormData {
    /// Sets the fields of `annotations` to these values, each as if it was entered. The others
    /// stay as they are, and so do fields that do not accept their value. Then the fields that
    /// functions calculate are calculated anew if there was a change.
    ///
    /// # Errors
    /// Fails when the fields cannot be calculated because no revisions are left.
    pub fn fill(
        &self,
        annotations: &mut AnnotationOverlay,
    ) -> AnnotationLayerResult<FormFillReport> {
        let snapshot = annotations.snapshot();
        let mut fields: BTreeMap<&str, Vec<&Field>> = BTreeMap::new();
        for field in &snapshot.data().fields {
            let name = field.definition.name.as_str();
            fields.entry(name).or_default().push(field);
        }
        let mut report = FormFillReport::default();
        for data in &self.fields {
            let Some(named) = fields.get(data.name.as_str()) else {
                report.reject(data, RejectionReason::UnknownField);
                continue;
            };
            for field in named {
                match data.value.fill(field, annotations) {
                    Ok(true) => report.changed.push(field.id),
                    Ok(false) => {}
                    Err(reason) => report.reject(data, reason),
                }
            }
        }
        if report.changed.is_empty() {
            return Ok(report);
        }
        let receipt = Self::edit(Operation::Calculate, annotations)?;
        if let Change::FieldsCalculated { fields, .. } = receipt.event.change {
            let known: BTreeSet<_> = report.changed.iter().copied().collect();
            let added = fields.into_iter().filter(|field| !known.contains(field));
            report.changed.extend(added);
        }
        Ok(report)
    }

    /// Makes one edit.
    fn edit(
        operation: Operation,
        annotations: &mut AnnotationOverlay,
    ) -> AnnotationLayerResult<AnnotationReceipt> {
        let request = AnnotationCommandRequest {
            target: None,
            command: AnnotationCommand {
                expected_revision: annotations.revision(),
                operation,
            },
        };
        annotations.accept_event(request, None, None)
    }
}

impl FormFillReport {
    /// Notes that the value of `field` was not filled in.
    fn reject(&mut self, field: &FormDataField, reason: RejectionReason) {
        self.rejected.push(RejectedValue {
            name: field.name.clone(),
            reason,
        });
    }
}

impl FormDataValue {
    /// Sets `field` of `annotations` to the value. Returns whether it had another one.
    fn fill(
        &self,
        field: &Field,
        annotations: &mut AnnotationOverlay,
    ) -> Result<bool, RejectionReason> {
        let content = &field.definition.content;
        let current = Self::of_field(content);
        if current.is_some_and(|current| current.texts() == self.texts()) {
            return Ok(false);
        }
        FormData::edit(self.operation(field)?, annotations)
            .map_err(RejectionReason::NotAccepted)?;
        Ok(true)
    }

    /// The edit that sets `field` to the value.
    fn operation(&self, field: &Field) -> Result<Operation, RejectionReason> {
        let id = field.id;
        Ok(match &field.definition.content {
            FieldKind::Text(_) => Operation::SetText {
                field: id,
                value: self.single()?.to_owned(),
            },
            FieldKind::Checkbox(_) => Operation::SetCheckbox {
                field: id,
                checked: !self.is_off()?,
            },
            FieldKind::CheckboxGroup(group) => Operation::SetCheckboxGroupSelection {
                field: id,
                selected: self.state(&group.options)?,
            },
            FieldKind::Radio(radio) => Operation::SetRadioSelection {
                field: id,
                selected: self.state(&radio.options)?,
            },
            FieldKind::ComboBox(combo) => {
                let text = self.single()?;
                let option = Self::option(text, &combo.options);
                let value = match option {
                    Ok(option) => ComboValue::Option(option),
                    Err(_) if text.is_empty() => ComboValue::Empty,
                    Err(_) if combo.editable => ComboValue::Text(text.to_owned()),
                    Err(reason) => return Err(reason),
                };
                Operation::SetComboValue { field: id, value }
            }
            FieldKind::ListBox(list) => Operation::SetListSelection {
                field: id,
                selection: self.selection(&list.options, &list.selection)?,
            },
            _ => return Err(RejectionReason::UnsuitableValue),
        })
    }

    /// The only text of the value.
    fn single(&self) -> Result<&str, RejectionReason> {
        match self.texts() {
            [] => Ok(""),
            [text] => Ok(text),
            _ => Err(RejectionReason::UnsuitableValue),
        }
    }

    /// Whether the value is the state in which no button is on.
    fn is_off(&self) -> Result<bool, RejectionReason> {
        let state = self.single()?;
        Ok(state.is_empty() || state.as_bytes() == OFF_STATE)
    }

    /// The option of a field of buttons that is selected; `None` when no button is on.
    fn state(&self, options: &[ChoiceOption]) -> Result<Option<OptionId>, RejectionReason> {
        if self.is_off()? {
            return Ok(None);
        }
        Self::option(self.single()?, options).map(Some)
    }

    /// The option in `options` with the value `text`, or else with the label.
    fn option(text: &str, options: &[ChoiceOption]) -> Result<OptionId, RejectionReason> {
        let by_value = options.iter().find(|option| option.export_value == text);
        by_value
            .or_else(|| options.iter().find(|option| option.label == text))
            .map(|option| option.id)
            .ok_or_else(|| RejectionReason::UnknownOption(text.to_owned()))
    }

    /// The options in `options` that are selected, as many as `current` allows.
    fn selection(
        &self,
        options: &[ChoiceOption],
        current: &ListSelection,
    ) -> Result<ListSelection, RejectionReason> {
        let mut selected = Vec::new();
        for text in self.texts() {
            match Self::option(text, options) {
                Ok(option) => selected.push(option),
                Err(_) if text.is_empty() => {}
                Err(reason) => return Err(reason),
            }
        }
        if let ListSelection::Single(_) = current {
            return match selected.as_slice() {
                [] => Ok(ListSelection::Single(None)),
                [option] => Ok(ListSelection::Single(Some(*option))),
                _ => Err(RejectionReason::UnsuitableValue),
            };
        }
        let in_order = options.iter().map(|option| option.id);
        let in_order = in_order.filter(|option| selected.contains(option));
        Ok(ListSelection::Multiple(in_order.collect()))
    }
}
