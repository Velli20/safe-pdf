//! The values of fields that are calculated from others.

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    field_behavior::FieldFunction,
    field_validation::FieldValue,
    fields::{ComboValue, Field, FieldId, FieldKind},
    models::DocumentData,
};

/// The new value of a calculated field.
pub(crate) struct CalculatedValue {
    /// The field.
    pub(crate) field: FieldId,
    /// Its content with the value.
    pub(crate) content: FieldKind,
}

/// Finds the fields that functions name.
struct FieldNames<'a> {
    /// The fields with each full name.
    fields: BTreeMap<&'a str, Vec<&'a Field>>,
}

impl<'a> FieldNames<'a> {
    /// The names of `fields`.
    fn new(fields: &'a [Field]) -> Self {
        let mut names: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for field in fields {
            let name = field.definition.name.as_str();
            names.entry(name).or_default().push(field);
        }
        Self { fields: names }
    }

    /// The fields whose values `function` uses, in its order.
    fn used_by(&self, function: &FieldFunction) -> Vec<&'a Field> {
        let mut used = Vec::new();
        for listed in &function.fields {
            let following = self.fields.range(listed.as_str()..);
            let named = following
                .take_while(|(name, _)| name.starts_with(listed.as_str()))
                .filter(|(name, _)| FieldFunction::covers(listed, name));
            used.extend(named.flat_map(|(_, fields)| fields));
        }
        used
    }
}

impl DocumentData {
    /// The fields calculated by functions, each after the calculated ones it uses, and otherwise
    /// in their own order. Those that depend on themselves are left out.
    pub fn calculation_order(&self) -> Vec<FieldId> {
        let names = FieldNames::new(&self.fields);
        let mut waiting: BTreeMap<FieldId, BTreeSet<FieldId>> = BTreeMap::new();
        for field in &self.fields {
            if let Some(function) = field.definition.behavior.calculation.function() {
                let used = names.used_by(function).into_iter();
                let calculated = used.filter(|used| {
                    let calculation = &used.definition.behavior.calculation;
                    calculation.function().is_some()
                });
                waiting.insert(field.id, calculated.map(|used| used.id).collect());
            }
        }
        let mut dependents: BTreeMap<FieldId, Vec<FieldId>> = BTreeMap::new();
        for (id, used) in &waiting {
            for used in used {
                dependents.entry(*used).or_default().push(*id);
            }
        }
        let is_ready = |used: &BTreeSet<_>| used.is_empty();
        let ready = waiting.iter().filter(|(_, used)| is_ready(used));
        let mut ready: BTreeSet<_> = ready.map(|(id, _)| *id).collect();
        let mut order = Vec::new();
        while let Some(id) = ready.pop_first() {
            order.push(id);
            for dependent in dependents.remove(&id).unwrap_or_default() {
                if let Some(used) = waiting.get_mut(&dependent) {
                    used.remove(&id);
                    if is_ready(used) {
                        ready.insert(dependent);
                    }
                }
            }
        }
        order
    }

    /// The calculated fields whose values are not what their functions result in now.
    pub(crate) fn outdated_values(&self) -> Vec<CalculatedValue> {
        let names = FieldNames::new(&self.fields);
        let mut values: BTreeMap<FieldId, FieldKind> = BTreeMap::new();
        for id in self.calculation_order() {
            let Some(field) = self.field(id) else {
                continue;
            };
            let Some(function) = field.definition.behavior.calculation.function() else {
                continue;
            };
            let used: Vec<_> = names
                .used_by(function)
                .into_iter()
                .map(|used| {
                    let content = values.get(&used.id).unwrap_or(&used.definition.content);
                    let text = content.value_text().unwrap_or_default();
                    used.definition.behavior.format.number(text).unwrap_or(0.0)
                })
                .collect();
            let content = &field.definition.content;
            let calculated = content.with_number(function.kind.apply(&used));
            if let Some(calculated) = calculated.filter(|calculated| calculated != content) {
                values.insert(id, calculated);
            }
        }
        let values = values.into_iter();
        values
            .map(|(field, content)| CalculatedValue { field, content })
            .collect()
    }

    /// The names that `function` lists of which there is neither a field nor a group.
    pub(crate) fn unknown_name<'a>(&self, function: &'a FieldFunction) -> Option<&'a String> {
        function.fields.iter().find(|listed| {
            let mut fields = self.fields.iter();
            !fields.any(|field| FieldFunction::covers(listed, &field.definition.name))
        })
    }
}

impl FieldKind {
    /// The value as one text, as calculations and exported data use it. `None` for several
    /// values, none, and fields without a value.
    #[must_use]
    pub fn value_text(&self) -> Option<&str> {
        let selected = match self {
            Self::Text(text) => return Some(&text.value),
            Self::ComboBox(combo) => match &combo.value {
                ComboValue::Text(text) => return Some(text),
                ComboValue::Option(id) => *id,
                ComboValue::Empty => return None,
            },
            Self::CheckboxGroup(group) => group.selected?,
            Self::Radio(radio) => radio.selected?,
            _ => return None,
        };
        let options = match self {
            Self::ComboBox(combo) => combo.options(),
            Self::CheckboxGroup(group) => group.options(),
            Self::Radio(radio) => radio.options(),
            _ => return None,
        };
        let option = options.iter().find(|option| option.id == selected)?;
        Some(&option.export_value)
    }

    /// This content with the value `number`; `None` when it cannot hold that.
    fn with_number(&self, number: f64) -> Option<Self> {
        if !number.is_finite() {
            return None;
        }
        let value = number.to_string();
        match self {
            Self::Text(text) => {
                text.validate_value(&value).ok()?;
                let mut text = text.clone();
                text.value = value;
                Some(Self::Text(text))
            }
            Self::ComboBox(combo) => {
                let mut options = combo.options.iter();
                let option = options.find(|option| option.export_value == value);
                let mut combo = combo.clone();
                combo.value = match option {
                    Some(option) => ComboValue::Option(option.id),
                    None => ComboValue::Text(value),
                };
                Some(Self::ComboBox(combo))
            }
            _ => None,
        }
    }
}
