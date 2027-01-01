//! Taking the values out of a document.

use std::collections::BTreeSet;

use pdf_annotation_core::{
    fields::{Field, FieldKind, ListSelection, TextMode},
    widgets::OFF_STATE,
};

use crate::form_data::{FormData, FormDataField, FormDataValue};

/// The state of a checkbox without options when it is on.
const CHECKED: &str = "Yes";

impl FormData {
    /// The values of `fields`. Passwords, buttons that only do something, signatures and
    /// fields without a name are left out. Of several fields with one name, the first counts.
    pub fn of_fields<'a>(fields: impl IntoIterator<Item = &'a Field>) -> Self {
        let mut names = BTreeSet::new();
        let fields = fields.into_iter().filter_map(|field| {
            let name = field.definition.name.as_str();
            let value = FormDataValue::of_field(&field.definition.content)?;
            (!name.is_empty() && names.insert(name)).then(|| FormDataField {
                name: name.to_owned(),
                value,
            })
        });
        Self {
            fields: fields.collect(),
        }
    }
}

impl FormDataValue {
    /// The value of a field with the content `content`; `None` for one that is not exported.
    pub(crate) fn of_field(content: &FieldKind) -> Option<Self> {
        let text = || content.value_text().unwrap_or_default().to_owned();
        match content {
            FieldKind::Text(field) if field.mode == TextMode::Password => None,
            FieldKind::Text(_) | FieldKind::ComboBox(_) => Some(Self::Text(text())),
            FieldKind::Checkbox(field) if field.checked => Some(Self::State(CHECKED.to_owned())),
            FieldKind::Checkbox(_) => Some(Self::off()),
            FieldKind::CheckboxGroup(_) | FieldKind::Radio(_) => Some(
                content
                    .value_text()
                    .map_or_else(Self::off, |state| Self::State(state.to_owned())),
            ),
            FieldKind::ListBox(field) => {
                let selected = field.selection.selected().iter().filter_map(|id| {
                    let option = field.options.iter().find(|option| option.id == *id)?;
                    Some(option.export_value.clone())
                });
                let mut selected: Vec<_> = selected.collect();
                Some(match field.selection {
                    ListSelection::Single(_) => Self::Text(selected.pop().unwrap_or_default()),
                    ListSelection::Multiple(_) => Self::List(selected),
                })
            }
            _ => None,
        }
    }

    /// The state in which no button is on.
    fn off() -> Self {
        Self::State(String::from_utf8_lossy(OFF_STATE).into_owned())
    }
}
