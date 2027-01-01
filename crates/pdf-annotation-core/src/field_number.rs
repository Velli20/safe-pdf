//! Numbers as form fields show them.

use serde::{Deserialize, Serialize};

/// The most decimals a number can be shown with.
pub const MAX_DECIMALS: u8 = 15;

/// The characters between the parts of a number.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
#[serde(rename_all = "snake_case")]
pub enum NumberSeparators {
    /// `1,234.56`
    #[default]
    CommaPoint,
    /// `1234.56`
    Point,
    /// `1.234,56`
    PointComma,
    /// `1234,56`
    Comma,
    /// `1'234.56`
    ApostrophePoint,
}

impl NumberSeparators {
    /// All of them, in the order in which scripts number them.
    const ALL: [Self; 5] = [
        Self::CommaPoint,
        Self::Point,
        Self::PointComma,
        Self::Comma,
        Self::ApostrophePoint,
    ];

    /// The one that scripts call `code`.
    pub(crate) fn from_code(code: u8) -> Option<Self> {
        Self::ALL.get(usize::from(code)).copied()
    }

    /// The number that scripts call this by.
    pub(crate) fn code(self) -> u8 {
        match self {
            Self::CommaPoint => 0,
            Self::Point => 1,
            Self::PointComma => 2,
            Self::Comma => 3,
            Self::ApostrophePoint => 4,
        }
    }

    /// The character before the decimals.
    fn decimal(self) -> char {
        match self {
            Self::CommaPoint | Self::Point | Self::ApostrophePoint => '.',
            Self::PointComma | Self::Comma => ',',
        }
    }

    /// The character between groups of three digits.
    fn group(self) -> Option<char> {
        match self {
            Self::CommaPoint => Some(','),
            Self::PointComma => Some('.'),
            Self::ApostrophePoint => Some('\''),
            Self::Point | Self::Comma => None,
        }
    }

    /// Reads `text`, a number as someone enters it. A point is also understood as the decimal
    /// separator when there is no comma, since calculated values are stored that way.
    pub(crate) fn parse(self, text: &str) -> Option<f64> {
        let text = text.trim();
        let (decimal, group) = if self.decimal() == ',' && text.contains(',') {
            (',', '.')
        } else {
            ('.', ',')
        };
        let (sign, digits) = match text.strip_prefix(['-', '+']) {
            Some(digits) if text.starts_with('-') => ("-", digits),
            Some(digits) => ("", digits),
            None => ("", text),
        };
        let (whole, fraction) = digits.split_once(decimal).unwrap_or((digits, ""));
        let mut groups = whole.split([group, '\'']);
        let first = groups.next().unwrap_or_default();
        let mut normalized = format!("{sign}0{first}");
        let is_grouped = whole.len() != first.len();
        if is_grouped && !(1..=3).contains(&first.len()) {
            return None;
        }
        for part in groups {
            if part.len() != 3 {
                return None;
            }
            normalized.push_str(part);
        }
        let is_number = !(whole.is_empty() && fraction.is_empty())
            && normalized
                .trim_start_matches('-')
                .bytes()
                .chain(fraction.bytes())
                .all(|digit| digit.is_ascii_digit());
        if !is_number {
            return None;
        }
        normalized.push('.');
        normalized.push_str(fraction);
        normalized.push('0');
        normalized
            .parse()
            .ok()
            .filter(|number: &f64| number.is_finite())
    }

    /// The digits of `value` without its sign, rounded to `decimals`.
    fn digits(self, value: f64, decimals: u8) -> String {
        // The next larger number makes halves that binary fractions fall short of round up.
        let rounded = format!("{:.*}", usize::from(decimals), value.abs().next_up());
        let (whole, fraction) = rounded.split_once('.').unwrap_or((&rounded, ""));
        let mut text = String::with_capacity(rounded.len().saturating_mul(2));
        for (index, digit) in whole.chars().enumerate() {
            let following = whole.len().saturating_sub(index);
            if index > 0
                && following.is_multiple_of(3)
                && let Some(group) = self.group()
            {
                text.push(group);
            }
            text.push(digit);
        }
        if !fraction.is_empty() {
            text.push(self.decimal());
            text.push_str(fraction);
        }
        text
    }
}

/// How negative numbers are told apart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
#[serde(rename_all = "snake_case")]
pub enum NegativeStyle {
    /// By a minus sign.
    #[default]
    Minus,
    /// By red text, without a sign.
    Red,
    /// By parentheses.
    Parentheses,
    /// By red text in parentheses.
    RedParentheses,
}

impl NegativeStyle {
    /// All of them, in the order in which scripts number them.
    const ALL: [Self; 4] = [
        Self::Minus,
        Self::Red,
        Self::Parentheses,
        Self::RedParentheses,
    ];

    /// The one that scripts call `code`.
    pub(crate) fn from_code(code: u8) -> Option<Self> {
        Self::ALL.get(usize::from(code)).copied()
    }

    /// The number that scripts call this by.
    pub(crate) fn code(self) -> u8 {
        match self {
            Self::Minus => 0,
            Self::Red => 1,
            Self::Parentheses => 2,
            Self::RedParentheses => 3,
        }
    }
}

/// Where the currency of an amount is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
#[serde(rename_all = "snake_case")]
pub enum CurrencyPosition {
    /// Before the number.
    #[default]
    Before,
    /// After the number.
    After,
}

/// How a field shows a number.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct NumberFormat {
    /// The number of decimals, at most [`MAX_DECIMALS`].
    pub decimals: u8,
    /// The characters between the parts of the number.
    pub separators: NumberSeparators,
    /// How negative numbers are told apart.
    pub negative: NegativeStyle,
    /// The currency with any space between it and the number; empty for a plain number.
    pub currency: String,
    /// Where the currency is.
    pub currency_position: CurrencyPosition,
}

impl NumberFormat {
    /// How `value` is shown.
    pub(crate) fn show(&self, value: f64) -> ShownValue {
        let digits = self.separators.digits(value, self.decimals);
        // A number that rounds to zero has no sign.
        let is_negative = value < 0.0 && digits.contains(|digit| matches!(digit, '1'..='9'));
        let amount = match self.currency_position {
            CurrencyPosition::Before => format!("{}{digits}", self.currency),
            CurrencyPosition::After => format!("{digits}{}", self.currency),
        };
        let text = match self.negative {
            _ if !is_negative => amount,
            NegativeStyle::Minus => format!("-{amount}"),
            NegativeStyle::Red => amount,
            NegativeStyle::Parentheses | NegativeStyle::RedParentheses => format!("({amount})"),
        };
        let is_red = matches!(
            self.negative,
            NegativeStyle::Red | NegativeStyle::RedParentheses
        );
        ShownValue {
            text,
            is_red: is_negative && is_red,
        }
    }
}

/// How a field shows a number that is a part of one, as a percentage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct PercentFormat {
    /// The number of decimals, at most [`MAX_DECIMALS`].
    pub decimals: u8,
    /// The characters between the parts of the number.
    pub separators: NumberSeparators,
}

impl PercentFormat {
    /// How `value` is shown.
    pub(crate) fn show(self, value: f64) -> ShownValue {
        let number = NumberFormat {
            decimals: self.decimals,
            separators: self.separators,
            currency: "%".to_owned(),
            currency_position: CurrencyPosition::After,
            ..NumberFormat::default()
        };
        number.show(value * 100.0)
    }
}

/// The value of a field as it is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownValue {
    /// The text.
    pub text: String,
    /// Whether the text is red instead of the color of the field.
    pub is_red: bool,
}

impl ShownValue {
    /// `text` in the color of the field.
    pub(crate) fn plain(text: String) -> Self {
        Self {
            text,
            is_red: false,
        }
    }
}
