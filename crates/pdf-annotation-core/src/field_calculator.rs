//! The values of fields that are calculated from others.

use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Bound,
};

use crate::{
    field_behavior::FieldFunction,
    field_validation::FieldValue,
    fields::{ComboValue, Field, FieldId, FieldKind},
};

/// The new value of a calculated field.
pub(crate) struct CalculatedValue {
    /// The field.
    pub(crate) field: FieldId,
    /// Its content with the value.
    pub(crate) content: FieldKind,
}

/// Calculates the values of fields by the functions they have.
pub struct FieldCalculator<'a> {
    /// The fields, in the order of their identities.
    fields: BTreeMap<FieldId, &'a Field>,
    /// The fields with each full name.
    names: BTreeMap<&'a str, Vec<&'a Field>>,
}

impl<'a> FieldCalculator<'a> {
    /// Prepares to calculate with `fields`, all those of a document.
    pub fn new(fields: impl IntoIterator<Item = &'a Field>) -> Self {
        let fields: BTreeMap<_, _> = fields.into_iter().map(|field| (field.id, field)).collect();
        let mut names: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for field in fields.values() {
            let name = field.definition.name.as_str();
            names.entry(name).or_default().push(*field);
        }
        Self { fields, names }
    }

    /// The fields that the name `listed` stands for: those with the name and those in the group
    /// with it.
    fn named<'this>(
        &'this self,
        listed: &'this str,
    ) -> impl Iterator<Item = &'a Field> + use<'this, 'a> {
        let following = self
            .names
            .range::<str, _>((Bound::Included(listed), Bound::Unbounded));
        following
            .take_while(move |(name, _)| name.starts_with(listed))
            .filter(move |(name, _)| FieldFunction::covers(listed, name))
            .flat_map(|(_, fields)| fields.iter().copied())
    }

    /// The fields whose values `function` uses, in its order.
    fn used_by<'this>(
        &'this self,
        function: &'this FieldFunction,
    ) -> impl Iterator<Item = &'a Field> + use<'this, 'a> {
        function.fields.iter().flat_map(|listed| self.named(listed))
    }

    /// The first name that `function` lists of which there is neither a field nor a group.
    pub(crate) fn unknown_name<'function>(
        &self,
        function: &'function FieldFunction,
    ) -> Option<&'function String> {
        let mut listed = function.fields.iter();
        listed.find(|listed| self.named(listed).next().is_none())
    }

    /// The fields calculated by functions, each after the calculated ones it uses, and otherwise
    /// in the order of their identities. Those that depend on themselves are left out.
    #[must_use]
    pub fn order(&self) -> Vec<FieldId> {
        let mut waiting: BTreeMap<FieldId, BTreeSet<FieldId>> = BTreeMap::new();
        let mut dependents: BTreeMap<FieldId, Vec<FieldId>> = BTreeMap::new();
        for field in self.fields.values() {
            let Some(function) = field.definition.behavior.calculation.function() else {
                continue;
            };
            let calculated = self.used_by(function).filter(|used| {
                let calculation = &used.definition.behavior.calculation;
                calculation.function().is_some()
            });
            let used: BTreeSet<_> = calculated.map(|used| used.id).collect();
            for used in &used {
                dependents.entry(*used).or_default().push(field.id);
            }
            waiting.insert(field.id, used);
        }
        let ready = waiting.iter().filter(|(_, used)| used.is_empty());
        let mut ready: BTreeSet<_> = ready.map(|(id, _)| *id).collect();
        let mut order = Vec::new();
        while let Some(id) = ready.pop_first() {
            order.push(id);
            for dependent in dependents.remove(&id).unwrap_or_default() {
                let Some(used) = waiting.get_mut(&dependent) else {
                    continue;
                };
                used.remove(&id);
                if used.is_empty() {
                    ready.insert(dependent);
                }
            }
        }
        order
    }

    /// The calculated fields whose values are not what their functions result in now.
    pub(crate) fn outdated_values(&self) -> Vec<CalculatedValue> {
        let mut values: BTreeMap<FieldId, FieldKind> = BTreeMap::new();
        for id in self.order() {
            let Some(definition) = self.fields.get(&id).map(|field| &field.definition) else {
                continue;
            };
            let Some(function) = definition.behavior.calculation.function() else {
                continue;
            };
            let used = self.used_by(function).map(|used| {
                let content = values.get(&used.id).unwrap_or(&used.definition.content);
                let text = content.value_text().unwrap_or_default();
                used.definition.behavior.format.number(text).unwrap_or(0.0)
            });
            let used: Vec<_> = used.collect();
            let calculated = definition.content.with_number(function.kind.apply(&used));
            if let Some(calculated) = calculated.filter(|new| *new != definition.content) {
                values.insert(id, calculated);
            }
        }
        let values = values.into_iter();
        values
            .map(|(field, content)| CalculatedValue { field, content })
            .collect()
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
