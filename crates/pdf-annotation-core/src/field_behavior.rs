//! How form fields format and calculate their values.
//!
//! Files state this as scripts. Those that are calls of the standard functions for it are
//! understood and evaluated here. No script is ever run; others are only known to be there.

use serde::{Deserialize, Serialize};

use crate::{
    error::FieldValidationError,
    field_date::{DateFormat, TimeFormat},
    field_number::{MAX_DECIMALS, NumberFormat, NumberSeparators, PercentFormat, ShownValue},
    fields::FieldKind,
};

/// The most characters a currency can have.
const MAX_CURRENCY_LENGTH: usize = 32;

/// What a field does with its value.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
#[serde(default)]
pub struct FieldBehavior {
    /// How the value is shown and what can be entered.
    pub format: FieldFormat,
    /// How the value follows from those of other fields.
    pub calculation: FieldCalculation,
    /// Whether a script of the document checks the value. It is kept, but not run.
    pub is_validated_by_script: bool,
}

/// How the value of a field is shown and what can be entered.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
pub enum FieldFormat {
    /// As it is.
    #[default]
    Plain,
    /// As a number or amount.
    Number(NumberFormat),
    /// As a percentage of the number that is the value.
    Percent(PercentFormat),
    /// As a date.
    Date(DateFormat),
    /// As a time.
    Time(TimeFormat),
    /// As a script of the document says, which is kept but not run. This cannot be chosen for a
    /// field that does not have it.
    Script,
}

impl FieldFormat {
    /// How `value` is shown; `None` when that is as it is, also because the format does not
    /// apply to it.
    #[must_use]
    pub fn show(&self, value: &str) -> Option<ShownValue> {
        match self {
            Self::Plain | Self::Script => None,
            Self::Number(format) => Some(format.show(format.separators.parse(value)?)),
            Self::Percent(format) => Some(format.show(format.separators.parse(value)?)),
            Self::Date(format) => format.show(value).map(ShownValue::plain),
            Self::Time(format) => format.show(value).map(ShownValue::plain),
        }
    }

    /// Checks that `value` can be shown in this format, as an empty one always can.
    ///
    /// # Errors
    /// Fails when it is not a number, date or time where the format requires one.
    pub(crate) fn check_value(&self, value: &str) -> Result<(), FieldValidationError> {
        if value.is_empty() || matches!(self, Self::Plain | Self::Script) {
            return Ok(());
        }
        match self.show(value) {
            Some(_) => Ok(()),
            None => Err(FieldValidationError::ValueNotInFormat),
        }
    }

    /// The number that `value` is; `None` when it is not one.
    pub(crate) fn number(&self, value: &str) -> Option<f64> {
        let separators = match self {
            Self::Number(format) => format.separators,
            Self::Percent(format) => format.separators,
            _ => NumberSeparators::default(),
        };
        separators.parse(value)
    }

    /// Checks what the format consists of.
    fn validate(&self) -> Result<(), FieldValidationError> {
        let is_valid = match self {
            Self::Plain | Self::Script | Self::Time(_) => true,
            Self::Number(format) => {
                format.decimals <= MAX_DECIMALS
                    && format.currency.chars().count() <= MAX_CURRENCY_LENGTH
                    && !format.currency.contains(char::is_control)
            }
            Self::Percent(format) => format.decimals <= MAX_DECIMALS,
            Self::Date(format) => format.is_valid(),
        };
        if is_valid {
            Ok(())
        } else {
            Err(FieldValidationError::InvalidFormat)
        }
    }
}

/// How the value of a field follows from those of others.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
pub enum FieldCalculation {
    /// It does not.
    #[default]
    None,
    /// By a function of the values of other fields.
    Function(FieldFunction),
    /// By a script of the document, which is kept but not run. This cannot be chosen for a field
    /// that does not have it.
    Script,
}

impl FieldCalculation {
    /// The function; `None` for a field that is not calculated or by a script.
    #[must_use]
    pub fn function(&self) -> Option<&FieldFunction> {
        match self {
            Self::Function(function) => Some(function),
            Self::None | Self::Script => None,
        }
    }
}

/// A function of the values of fields.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct FieldFunction {
    /// What is calculated.
    pub kind: FunctionKind,
    /// The full names of the fields. The name of a group stands for all fields in it. A field
    /// that is no number counts as zero.
    pub fields: Vec<String>,
}

impl FieldFunction {
    /// Whether the value of the field `name` is one of those used.
    #[must_use]
    pub fn uses(&self, name: &str) -> bool {
        self.fields.iter().any(|field| Self::covers(field, name))
    }

    /// Whether `name` is the field `listed` or in the group `listed`.
    pub(crate) fn covers(listed: &str, name: &str) -> bool {
        name.strip_prefix(listed)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    }

    /// Follows the change of the name `old` of a field to `new`. A group that the field leaves
    /// stays, for the other fields in it. Returns whether something changed.
    pub(crate) fn rename(&mut self, old: &str, new: &str) -> bool {
        if !self.uses(old) {
            return false;
        }
        let before = self.fields.clone();
        for field in &mut self.fields {
            if field == old {
                *field = new.to_owned();
            }
        }
        if !self.uses(new) {
            self.fields.push(new.to_owned());
        }
        self.fields != before
    }
}

/// What a [`FieldFunction`] calculates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
#[serde(rename_all = "snake_case")]
pub enum FunctionKind {
    /// The sum.
    Sum,
    /// The product.
    Product,
    /// The sum divided by the number of fields.
    Average,
    /// The smallest value.
    Minimum,
    /// The largest value.
    Maximum,
}

impl FunctionKind {
    /// Applies the function to `values`, rounded as viewers do.
    pub(crate) fn apply(self, values: &[f64]) -> f64 {
        const PRECISION: f64 = 1e6;
        let Some((first, others)) = values.split_first() else {
            return 0.0;
        };
        let others = others.iter().copied();
        let result = match self {
            Self::Sum => others.fold(*first, |sum, value| sum + value),
            Self::Product => others.fold(*first, |product, value| product * value),
            Self::Average => {
                let sum = others.fold(*first, |sum, value| sum + value);
                num_traits::ToPrimitive::to_f64(&values.len()).map_or(0.0, |count| sum / count)
            }
            Self::Minimum => others.fold(*first, f64::min),
            Self::Maximum => others.fold(*first, f64::max),
        };
        let rounded = (result * PRECISION).round() / PRECISION;
        // Large numbers have no decimals to round, and a zero has no sign.
        if rounded.is_finite() {
            rounded + 0.0
        } else {
            result
        }
    }
}

impl FieldBehavior {
    /// Checks the behavior of a field of the kind `kind`, apart from the fields it names.
    ///
    /// # Errors
    /// Fails when a field of that kind has no text to format or calculate, a format is invalid
    /// or a function has no fields.
    pub(crate) fn validate(&self, kind: &FieldKind) -> Result<(), FieldValidationError> {
        let has_text = matches!(kind, FieldKind::Text(_) | FieldKind::ComboBox(_));
        let is_plain = matches!(self.format, FieldFormat::Plain | FieldFormat::Script);
        if !has_text && !(is_plain && self.calculation.function().is_none()) {
            return Err(FieldValidationError::BehaviorNotSupported);
        }
        self.format.validate()?;
        let function = self.calculation.function();
        if function.is_some_and(|function| function.fields.is_empty()) {
            return Err(FieldValidationError::NoCalculatedFields);
        }
        Ok(())
    }

    /// Checks that this keeps what only the document can state, of which `before` tells whether
    /// the field has it.
    ///
    /// # Errors
    /// Fails when it says that there is a script where there is none, or the other way around
    /// for one that checks the value.
    pub(crate) fn check_scripts(&self, before: &Self) -> Result<(), FieldValidationError> {
        let adds_format = self.format == FieldFormat::Script && before.format != self.format;
        let adds_calculation =
            self.calculation == FieldCalculation::Script && before.calculation != self.calculation;
        if adds_format
            || adds_calculation
            || self.is_validated_by_script != before.is_validated_by_script
        {
            return Err(FieldValidationError::ScriptNotKept);
        }
        Ok(())
    }
}
