//! Bullets and numbers of list items.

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
