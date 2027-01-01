//! Bullets and numbers of list items.

use std::fmt::{self, Display, Formatter};

/// What a list item starts with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ListLabel {
    /// How the number is written, if it is one.
    pub style: LabelStyle,
    /// The number, which is 0 for bullets.
    pub number: u32,
    /// What is around the number.
    pub punctuation: LabelPunctuation,
}

/// How the label of a list item is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LabelStyle {
    /// A bullet or dash.
    Bullet,
    /// A number such as `1`.
    Decimal,
    /// A letter such as `a`.
    LowerLetter,
    /// A letter such as `A`.
    UpperLetter,
    /// A number such as `ii`.
    LowerRoman,
    /// A number such as `II`.
    UpperRoman,
}

/// What is around the number of a list item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LabelPunctuation {
    /// A period after it, as in `1.`.
    Period,
    /// A parenthesis after it, as in `1)`.
    Parenthesis,
    /// Parentheses around it, as in `(1)`.
    Parentheses,
}

impl ListLabel {
    /// A bullet.
    pub const BULLET: Self = Self {
        style: LabelStyle::Bullet,
        number: 0,
        punctuation: LabelPunctuation::Period,
    };

    /// What `marker`, a number or letter with punctuation, can stand for: `i.` can be a Roman
    /// number or a letter. Roman numbers come first. Those with several parts are not among them.
    pub(crate) fn readings(marker: &str) -> Vec<Self> {
        let (punctuation, number) = if let Some(rest) = marker.strip_prefix('(') {
            let Some(number) = rest.strip_suffix(')') else {
                return Vec::new();
            };
            (LabelPunctuation::Parentheses, number)
        } else if let Some(number) = marker.strip_suffix(')') {
            (LabelPunctuation::Parenthesis, number)
        } else if let Some(number) = marker.strip_suffix('.') {
            (LabelPunctuation::Period, number)
        } else {
            return Vec::new();
        };
        let label = |(style, number)| Self {
            style,
            number,
            punctuation,
        };
        LabelStyle::readings(number)
            .into_iter()
            .map(label)
            .collect()
    }

    /// The label that comes after this one in a list.
    pub(crate) fn next(self) -> Self {
        match self.style {
            LabelStyle::Bullet => self,
            _ => Self {
                number: self.number.saturating_add(1),
                ..self
            },
        }
    }
}

impl LabelStyle {
    /// The styles that `number` can be written in, with what it is then.
    fn readings(number: &str) -> Vec<(Self, u32)> {
        if let Ok(number) = number.parse() {
            return vec![(Self::Decimal, number)];
        }
        let lower = number.to_ascii_lowercase();
        let is_lower = lower == number;
        let roman = roman_number(&lower).map(|value| {
            let style = if is_lower {
                Self::LowerRoman
            } else {
                Self::UpperRoman
            };
            (style, value)
        });
        let letter = match lower.as_bytes() {
            [letter @ b'a'..=b'z'] => {
                let style = if is_lower {
                    Self::LowerLetter
                } else {
                    Self::UpperLetter
                };
                let value = letter.saturating_sub(b'a').saturating_add(1);
                Some((style, u32::from(value)))
            }
            _ => None,
        };
        roman.into_iter().chain(letter).collect()
    }
}

impl Display for ListLabel {
    /// Writes the label as it is in the text.
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        let number = match self.style {
            LabelStyle::Bullet => return formatter.write_str("\u{2022}"),
            LabelStyle::Decimal => self.number.to_string(),
            LabelStyle::LowerLetter => letter(self.number),
            LabelStyle::UpperLetter => letter(self.number).to_uppercase(),
            LabelStyle::LowerRoman => roman_text(self.number),
            LabelStyle::UpperRoman => roman_text(self.number).to_uppercase(),
        };
        match self.punctuation {
            LabelPunctuation::Period => write!(formatter, "{number}."),
            LabelPunctuation::Parenthesis => write!(formatter, "{number})"),
            LabelPunctuation::Parentheses => write!(formatter, "({number})"),
        }
    }
}

/// The small letter with this number. After `z` comes `aa`, then `bb`.
fn letter(number: u32) -> String {
    let index = number.saturating_sub(1);
    let letter = char::from_u32(u32::from(b'a').saturating_add(index % 26));
    let count = usize::try_from(index / 26).unwrap_or_default();
    letter.map_or_else(String::new, |letter| {
        // No list has so many items, but a caller can state any number.
        std::iter::repeat_n(letter, count.saturating_add(1).min(8)).collect()
    })
}

/// A number as a Roman one in small letters, or as it is when there is none.
fn roman_text(number: u32) -> String {
    const VALUES: [(u32, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    if !(1..4000).contains(&number) {
        return number.to_string();
    }
    let mut rest = number;
    let mut text = String::new();
    for (value, letters) in VALUES {
        while let Some(less) = rest.checked_sub(value) {
            text.push_str(letters);
            rest = less;
        }
    }
    text
}

/// The value of a Roman number in small letters up to `xxxix`; `None` when it is not written as
/// usual.
fn roman_number(text: &str) -> Option<u32> {
    const ONES: [&str; 10] = ["", "i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix"];
    let rest = text.trim_start_matches('x');
    let tens = text
        .len()
        .checked_sub(rest.len())
        .filter(|tens| *tens <= 3)?;
    let ones = ONES.iter().position(|ones| *ones == rest)?;
    let value = tens.checked_mul(10)?.checked_add(ones)?;
    u32::try_from(value).ok().filter(|value| *value > 0)
}
