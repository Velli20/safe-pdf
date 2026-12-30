//! Bullets and numbers of lists.

use crate::text_line::{LineCharacter, TextLine, TextSpan};

/// The most digits of a number. Longer ones are more often years or amounts.
const MOST_DIGITS: usize = 3;
/// The most letters of a Roman numeral, as in `xviii`.
const MOST_NUMERALS: usize = 5;
/// The characters that are bullets wherever they start a line. The private ones are those of
/// common symbol fonts.
const BULLETS: [char; 25] = [
    '\u{2022}', '\u{2023}', '\u{2043}', '\u{2219}', '\u{25A0}', '\u{25A1}', '\u{25AA}', '\u{25AB}',
    '\u{25B6}', '\u{25B8}', '\u{25BA}', '\u{25C6}', '\u{25C7}', '\u{25CB}', '\u{25CF}', '\u{25E6}',
    '\u{2713}', '\u{2714}', '\u{2756}', '\u{27A2}', '\u{F076}', '\u{F0A7}', '\u{F0B7}', '\u{F0D8}',
    '\u{F0FC}',
];

/// What a list item starts with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListMarker {
    /// What it consists of.
    pub kind: ListMarkerKind,
    /// The characters.
    pub span: TextSpan,
}

/// What a list marker consists of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListMarkerKind {
    /// A bullet, which cannot be part of a sentence as the others can.
    Bullet,
    /// A dash or asterisk.
    Dash,
    /// A number, such as `1.`, `(2)` or `3.1.`.
    Number,
    /// A letter or Roman numeral, such as `a)` or `iv.`.
    Letter,
}

impl ListMarker {
    /// Finds the marker that `line`, the one with this `index`, starts with.
    pub(crate) fn at_start_of(line: &TextLine, index: usize) -> Option<Self> {
        let is_space = |found: &LineCharacter| found.character.is_whitespace();
        let start = line.characters.iter().position(|found| !is_space(found))?;
        let text = line.characters.get(start..)?;
        let word = text.split(is_space).next()?;
        let first = word.first()?.character;

        let (kind, length) = if BULLETS.contains(&first) {
            (ListMarkerKind::Bullet, 1)
        } else {
            let word: String = word.iter().map(|found| found.character).collect();
            (ListMarkerKind::of_word(&word)?, word.chars().count())
        };
        Some(Self {
            kind,
            span: TextSpan {
                line: index,
                characters: start..start.saturating_add(length),
            },
        })
    }

    /// Whether `line`, which it was found in, holds nothing else.
    pub(crate) fn is_all_of(&self, line: &TextLine) -> bool {
        let mut rest = line.characters.iter().skip(self.span.characters.end);
        rest.all(|found| found.character.is_whitespace())
    }
}

impl ListMarkerKind {
    /// A lower-case word for the kind.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Bullet => "bullet",
            Self::Dash => "dash",
            Self::Number => "number",
            Self::Letter => "letter",
        }
    }

    /// The kind of marker that `word` is, if it is one.
    fn of_word(word: &str) -> Option<Self> {
        if matches!(word, "-" | "*" | "\u{2013}" | "\u{2014}") {
            return Some(Self::Dash);
        }
        let label = word.strip_prefix('(').unwrap_or(word);
        let label = label.strip_suffix(['.', ')'])?;
        let is_number = |part: &str| {
            (1..=MOST_DIGITS).contains(&part.len())
                && part.bytes().all(|byte| byte.is_ascii_digit())
        };
        if label.split('.').all(is_number) {
            return Some(Self::Number);
        }
        let mut letters = label.chars();
        let is_letter = letters.next().is_some_and(char::is_alphabetic) && letters.next().is_none();
        let is_numeral = (1..=MOST_NUMERALS).contains(&label.len())
            && (label.bytes().all(|byte| b"ivx".contains(&byte))
                || label.bytes().all(|byte| b"IVX".contains(&byte)));
        (is_letter || is_numeral).then_some(Self::Letter)
    }
}
