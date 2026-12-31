//! The scripts that state how fields format and calculate their values.

use crate::{
    field_behavior::{FieldBehavior, FieldCalculation, FieldFormat, FieldFunction, FunctionKind},
    field_date::{DateFormat, TimeFormat},
    field_number::{
        CurrencyPosition, NegativeStyle, NumberFormat, NumberSeparators, PercentFormat,
    },
    fields::FieldKind,
    pdf_data::{FieldActions, FieldScript},
    script_call::{ScriptCall, ScriptValue},
};
use pdf_object_reader::{FromPdfObject, ObjectAccess, ObjectContext, ReadResult, text_string};
use std::sync::Arc;

/// The scripts that make viewers format a field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormatScripts {
    /// The one that checks what is entered.
    pub keystroke: String,
    /// The one that formats the value.
    pub format: String,
}

impl FieldFormat {
    /// The scripts that state this format; `None` when it has none that could be written.
    #[must_use]
    pub fn scripts(&self) -> Option<FormatScripts> {
        let (function, arguments) = match self {
            Self::Plain | Self::Script => return None,
            Self::Number(format) => {
                let arguments = vec![
                    ScriptValue::Number(format.decimals.into()),
                    ScriptValue::Number(format.separators.code().into()),
                    ScriptValue::Number(format.negative.code().into()),
                    ScriptValue::Number(0.0),
                    ScriptValue::Text(format.currency.clone()),
                    ScriptValue::Boolean(format.currency_position == CurrencyPosition::Before),
                ];
                ("AFNumber", arguments)
            }
            Self::Percent(format) => {
                let arguments = vec![
                    ScriptValue::Number(format.decimals.into()),
                    ScriptValue::Number(format.separators.code().into()),
                ];
                ("AFPercent", arguments)
            }
            Self::Date(format) => {
                let pattern = [ScriptValue::Text(format.pattern.clone())];
                return Some(FormatScripts {
                    keystroke: ScriptCall::new("AFDate_KeystrokeEx", pattern.clone()).to_string(),
                    format: ScriptCall::new("AFDate_FormatEx", pattern).to_string(),
                });
            }
            Self::Time(format) => ("AFTime", vec![ScriptValue::Number(format.code().into())]),
        };
        let call = |event: &str| {
            let call = ScriptCall {
                function: format!("{function}_{event}"),
                arguments: arguments.clone(),
            };
            call.to_string()
        };
        Some(FormatScripts {
            keystroke: call("Keystroke"),
            format: call("Format"),
        })
    }

    /// The format that `actions` state.
    fn of(actions: &FieldActions) -> Self {
        let keystroke = actions.keystroke.as_ref();
        let Some(format) = &actions.format else {
            return if keystroke.is_some() {
                Self::Script
            } else {
                Self::Plain
            };
        };
        let Some(call) = format.call() else {
            return Self::Script;
        };
        // One that checks what is entered in another way would be lost.
        let group = call.function.split('_').next().unwrap_or_default();
        let is_standard = keystroke.is_none_or(|keystroke| {
            keystroke.call().is_some_and(|keystroke| {
                let function = keystroke.function.strip_prefix(group);
                function.is_some_and(|rest| matches!(rest, "_Keystroke" | "_KeystrokeEx"))
            })
        });
        call.format()
            .filter(|_| is_standard)
            .unwrap_or(Self::Script)
    }
}

impl FieldFunction {
    /// The script that states this function.
    #[must_use]
    pub fn script(&self) -> String {
        let arguments = [
            ScriptValue::Text(self.kind.code().to_owned()),
            ScriptValue::List(self.fields.clone()),
        ];
        ScriptCall::new("AFSimple_Calculate", arguments).to_string()
    }
}

impl FunctionKind {
    /// All of them.
    const ALL: [Self; 5] = [
        Self::Sum,
        Self::Product,
        Self::Average,
        Self::Minimum,
        Self::Maximum,
    ];

    /// What scripts call the function.
    fn code(self) -> &'static str {
        match self {
            Self::Sum => "SUM",
            Self::Product => "PRD",
            Self::Average => "AVG",
            Self::Minimum => "MIN",
            Self::Maximum => "MAX",
        }
    }
}

impl ScriptCall {
    /// The format that the call applies, if it is one that can be written again.
    fn format(&self) -> Option<FieldFormat> {
        let format = match (self.function.as_str(), self.arguments.as_slice()) {
            ("AFNumber_Format", [decimals, separators, negative, _, currency, is_before]) => {
                FieldFormat::Number(NumberFormat {
                    decimals: decimals.as_small_number()?,
                    separators: NumberSeparators::from_code(separators.as_small_number()?)?,
                    negative: NegativeStyle::from_code(negative.as_small_number()?)?,
                    currency: currency.as_text()?.to_owned(),
                    currency_position: if is_before.as_flag()? {
                        CurrencyPosition::Before
                    } else {
                        CurrencyPosition::After
                    },
                })
            }
            ("AFPercent_Format", [decimals, separators, rest @ ..]) => {
                let is_after = match rest {
                    [] => true,
                    [is_before] => !is_before.as_flag()?,
                    _ => false,
                };
                FieldFormat::Percent(PercentFormat {
                    decimals: decimals.as_small_number().filter(|_| is_after)?,
                    separators: NumberSeparators::from_code(separators.as_small_number()?)?,
                })
            }
            ("AFDate_Format", [code]) => {
                FieldFormat::Date(DateFormat::from_code(code.as_small_number()?)?)
            }
            ("AFDate_FormatEx", [pattern]) => FieldFormat::Date(DateFormat {
                pattern: pattern.as_text()?.to_owned(),
            }),
            ("AFTime_Format", [code]) => {
                FieldFormat::Time(TimeFormat::from_code(code.as_small_number()?)?)
            }
            ("AFTime_FormatEx", [pattern]) => {
                FieldFormat::Time(TimeFormat::from_pattern(pattern.as_text()?)?)
            }
            _ => return None,
        };
        Some(format)
    }

    /// The function that the call calculates.
    fn calculation(&self) -> Option<FieldFunction> {
        let ("AFSimple_Calculate", [kind, fields]) =
            (self.function.as_str(), self.arguments.as_slice())
        else {
            return None;
        };
        let code = kind.as_text()?;
        let fields = match fields {
            ScriptValue::List(fields) => fields.clone(),
            ScriptValue::Text(fields) => fields
                .split(',')
                .map(|field| field.trim().to_owned())
                .collect(),
            _ => return None,
        };
        let kind = FunctionKind::ALL
            .into_iter()
            .find(|kind| kind.code() == code)?;
        Some(FieldFunction { kind, fields })
    }
}

impl FieldScript {
    /// The call that the script consists of, if it is one.
    fn call(&self) -> Option<ScriptCall> {
        let Self::Script(script) = self else {
            return None;
        };
        ScriptCall::parse(&text_string::decode(script).ok()?)
    }
}

impl FieldBehavior {
    /// The behavior that `actions` give a field of the kind `kind`.
    pub(crate) fn of(actions: &FieldActions, kind: &FieldKind) -> Self {
        let format = FieldFormat::of(actions);
        let calculation = match &actions.calculate {
            None => FieldCalculation::None,
            Some(script) => script
                .call()
                .and_then(|call| call.calculation())
                .map_or(FieldCalculation::Script, FieldCalculation::Function),
        };
        let known = Self {
            format,
            calculation,
            is_validated_by_script: actions.validate.is_some(),
        };
        if known.validate(kind).is_ok() {
            return known;
        }
        // What could not be chosen for the field is left to the document.
        let format = Self {
            format: known.format,
            ..Self::default()
        };
        let calculation = Self {
            calculation: known.calculation,
            ..Self::default()
        };
        Self {
            format: match format.validate(kind) {
                Ok(()) => format.format,
                Err(_) => FieldFormat::Script,
            },
            calculation: match calculation.validate(kind) {
                Ok(()) => calculation.calculation,
                Err(_) => FieldCalculation::Script,
            },
            is_validated_by_script: known.is_validated_by_script,
        }
    }
}

/// The text of a script, which a string or a stream holds.
pub struct ScriptText(
    /// The bytes of the text string.
    pub Arc<[u8]>,
);

impl FromPdfObject for ScriptText {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        if let Ok(stream) = context.reborrow().stream() {
            return Ok(Self(stream.stream().raw_data().into()));
        }
        Ok(Self(context.decode()?))
    }
}
