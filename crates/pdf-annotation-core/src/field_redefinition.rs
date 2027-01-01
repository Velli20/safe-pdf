//! Rules for changing the definitions of fields that exist.

use std::{collections::BTreeSet, mem};

use crate::{
    error::{CoreError, FieldValidationError},
    field_behavior::{FieldCalculation, FieldFunction},
    field_calculator::FieldCalculator,
    fields::{ChoiceOption, ComboValue, Field, FieldId, FieldKind, NewField},
    kind::AnnotationKind,
    models::DocumentData,
    validate::Validate,
    widgets::OFF_STATE,
};

impl DocumentData {
    /// The fields after the definition of the field `id` was replaced by `definition`. The others
    /// change where they name it.
    ///
    /// # Errors
    /// Fails when there is no such field or it cannot be defined this way, as when its widgets
    /// or its current value do not fit.
    pub(crate) fn with_definition<E: std::error::Error + 'static>(
        &self,
        id: FieldId,
        definition: NewField,
    ) -> Result<Vec<Field>, CoreError<E>> {
        let field = self.field(id).ok_or(CoreError::MissingField(id))?;
        let before = &field.definition;
        if mem::discriminant(&before.content) != mem::discriminant(&definition.content) {
            return Err(CoreError::IncompatibleFieldCommand(id));
        }
        let after = NewField {
            metadata: before.metadata.clone(),
            ..definition
        };
        after.validate()?;
        after.check_change(before)?;
        let is_renamed = before.name != after.name;
        if is_renamed {
            self.check_name(&after.name, Some(id))?;
        }
        let after = Field {
            id,
            definition: after,
        };
        for annotation in &self.annotations {
            if let AnnotationKind::Widget(binding) = &annotation.content.payload
                && binding.field() == id
            {
                binding.check_target(&after)?;
            }
        }

        let is_recalculated = before.behavior.calculation != after.definition.behavior.calculation;
        let name = is_renamed.then(|| after.definition.name.clone());
        let mut edited = self.clone_fields();
        if let Some(name) = &name {
            for other in edited.fields.iter_mut().filter(|other| other.id != id) {
                other.definition.follow_name(&before.name, name);
            }
        }
        if let Some(edited) = edited.field_mut(id) {
            *edited = after;
        }
        if is_renamed || is_recalculated {
            edited.check_calculation(id)?;
        }
        Ok(edited.fields)
    }

    /// Checks that a field can be named `name`. `renamed` is the one that is to get another
    /// name.
    ///
    /// # Errors
    /// Fails when a part of the name is empty, or another field or group has it.
    pub(crate) fn check_name(
        &self,
        name: &str,
        renamed: Option<FieldId>,
    ) -> Result<(), FieldValidationError> {
        if name.split('.').any(str::is_empty) {
            return Err(FieldValidationError::InvalidName(name.to_owned()));
        }
        let mut others = self.fields.iter().filter(|field| Some(field.id) != renamed);
        let is_taken = others.any(|other| {
            let other = other.definition.name.as_str();
            // Fields without a name are in no one's way.
            !other.is_empty()
                && (FieldFunction::covers(other, name) || FieldFunction::covers(name, other))
        });
        if is_taken {
            return Err(FieldValidationError::NameTaken(name.to_owned()));
        }
        Ok(())
    }

    /// Checks that the calculation of the field `id` can be done.
    fn check_calculation(&self, id: FieldId) -> Result<(), FieldValidationError> {
        let field = self.field(id);
        let Some(function) =
            field.and_then(|field| field.definition.behavior.calculation.function())
        else {
            return Ok(());
        };
        let calculator = FieldCalculator::new(&self.fields);
        if let Some(unknown) = calculator.unknown_name(function) {
            return Err(FieldValidationError::UnknownCalculatedField(
                unknown.clone(),
            ));
        }
        if !calculator.order().contains(&id) {
            return Err(FieldValidationError::CircularCalculation);
        }
        Ok(())
    }

    /// A copy of this without the annotations.
    fn clone_fields(&self) -> Self {
        Self {
            document: self.document.clone(),
            fields: self.fields.clone(),
            annotations: Vec::new(),
            ..*self
        }
    }
}

impl NewField {
    /// Follows the change of the name `old` of another field to `new`.
    fn follow_name(&mut self, old: &str, new: &str) {
        if let FieldCalculation::Function(function) = &mut self.behavior.calculation {
            function.rename(old, new);
        }
    }

    /// Checks what a valid definition has to keep of `before`, and that its value fits.
    fn check_change(&self, before: &Self) -> Result<(), FieldValidationError> {
        self.behavior.check_scripts(&before.behavior)?;
        if let FieldKind::ComboBox(combo) = &self.content
            && let ComboValue::Text(_) = &combo.value
            && !combo.editable
            && self.content != before.content
        {
            return Err(FieldValidationError::CustomTextNotAllowed);
        }
        if self.behavior.format != before.behavior.format || self.content != before.content {
            let value = self.content.value_text().unwrap_or_default();
            self.behavior.format.check_value(value)?;
        }
        let is_fixed = matches!(
            self.content,
            FieldKind::Button(_) | FieldKind::Unsupported(_)
        );
        if is_fixed && self.content != before.content {
            return Err(FieldValidationError::ContentFixed);
        }
        // The names of options that were not read from a document are not in use yet.
        if self.metadata.source.is_none() {
            return Ok(());
        }
        match (&before.content, &self.content) {
            (FieldKind::CheckboxGroup(before), FieldKind::CheckboxGroup(after)) => {
                ButtonOptions(&after.options).check_change(&before.options)
            }
            (FieldKind::Radio(before), FieldKind::Radio(after)) => {
                ButtonOptions(&after.options).check_change(&before.options)
            }
            _ => Ok(()),
        }
    }
}

/// The options of a field whose widgets are buttons.
struct ButtonOptions<'a>(&'a [ChoiceOption]);

impl ButtonOptions<'_> {
    /// Checks that options in `before` are as they were, and that others can name the states of
    /// buttons.
    fn check_change(&self, before: &[ChoiceOption]) -> Result<(), FieldValidationError> {
        let mut values: BTreeSet<_> = before
            .iter()
            .map(|option| option.export_value.as_str())
            .collect();
        for option in self.0 {
            let known = before.iter().find(|known| known.id == option.id);
            if let Some(known) = known {
                if known != option {
                    return Err(FieldValidationError::ButtonOptionFixed(option.id));
                }
                continue;
            }
            let value = option.export_value.as_str();
            let is_plain = !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_graphic());
            if !is_plain || value.as_bytes() == OFF_STATE || !values.insert(value) {
                return Err(FieldValidationError::InvalidButtonValue(value.to_owned()));
            }
        }
        Ok(())
    }
}
