//! Lists.

use std::iter;

use pdf_structure::ListNumbering;

use crate::{layout_flow::Block, layout_style::TextStyle};

/// The greatest number written in Roman numerals.
const GREATEST_ROMAN: u32 = 3999;
/// The number of letters numbers are written with.
const LETTER_COUNT: u32 = 26;

/// A numeral with its value.
struct RomanNumeral {
    /// The value.
    value: u32,
    /// The letters.
    letters: &'static str,
}

/// The Roman numerals, from the greatest.
const ROMAN_NUMERALS: [RomanNumeral; 13] = [
    RomanNumeral::new(1000, "M"),
    RomanNumeral::new(900, "CM"),
    RomanNumeral::new(500, "D"),
    RomanNumeral::new(400, "CD"),
    RomanNumeral::new(100, "C"),
    RomanNumeral::new(90, "XC"),
    RomanNumeral::new(50, "L"),
    RomanNumeral::new(40, "XL"),
    RomanNumeral::new(10, "X"),
    RomanNumeral::new(9, "IX"),
    RomanNumeral::new(5, "V"),
    RomanNumeral::new(4, "IV"),
    RomanNumeral::new(1, "I"),
];

impl RomanNumeral {
    /// The numeral `letters`, which stands for `value`.
    const fn new(value: u32, letters: &'static str) -> Self {
        Self { value, letters }
    }
}

/// One item of a list.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ListItem {
    /// The label, or `None` for the one the list's numbering gives the item.
    pub label: Option<String>,
    /// What the item holds, from top to bottom, which can be another list.
    pub content: Vec<Block>,
}

impl ListItem {
    /// An item labeled by the list.
    #[must_use]
    pub fn new(content: Vec<Block>) -> Self {
        Self {
            label: None,
            content,
        }
    }
}

/// A list, which may continue over several pages. Labels are on the left of the items.
#[derive(Debug, Clone, PartialEq)]
pub struct List {
    /// How the items are labeled. PDF/UA requires it to describe the labels of the items'
    /// own too, so it cannot be [`ListNumbering::None`] then.
    pub numbering: ListNumbering,
    /// The number of the first item.
    pub start: u32,
    /// The appearance of the labels. Its font needs glyphs for the bullets `•`, `◦` or `▪`
    /// if the numbering uses them.
    pub label_style: TextStyle,
    /// How far the items are indented, in points. They are indented further when a label
    /// needs it.
    pub indent: f32,
    /// The items.
    pub items: Vec<ListItem>,
}

impl List {
    /// The labels of the items.
    pub(crate) fn labels(&self) -> impl Iterator<Item = Option<String>> {
        let numbers = iter::successors(Some(self.start), |number| Some(number.saturating_add(1)));
        self.items.iter().zip(numbers).map(|(item, number)| {
            let label = item.label.clone();
            label.or_else(|| self.numbered_label(number))
        })
    }

    /// The label the numbering gives the item with the number `number`.
    fn numbered_label(&self, number: u32) -> Option<String> {
        let numeral = match self.numbering {
            ListNumbering::None => return None,
            ListNumbering::Disc => return Some("•".to_owned()),
            ListNumbering::Circle => return Some("◦".to_owned()),
            ListNumbering::Square => return Some("▪".to_owned()),
            ListNumbering::Decimal => None,
            ListNumbering::UpperRoman => number.to_roman(),
            ListNumbering::LowerRoman => number.to_roman().map(|roman| roman.to_ascii_lowercase()),
            ListNumbering::UpperAlpha => number
                .to_letters()
                .map(|letters| letters.to_ascii_uppercase()),
            ListNumbering::LowerAlpha => number.to_letters(),
        };
        // Also for numbers the others cannot express.
        let numeral = numeral.unwrap_or_else(|| number.to_string());
        Some(format!("{numeral}."))
    }
}

/// Numbers written with letters.
trait LetteredNumber {
    /// The number in uppercase Roman numerals, if it has a customary form.
    fn to_roman(self) -> Option<String>;

    /// The number in lowercase letters, where `z` is followed by `aa`; `None` for zero.
    fn to_letters(self) -> Option<String>;
}

impl LetteredNumber for u32 {
    fn to_roman(self) -> Option<String> {
        if !(1..=GREATEST_ROMAN).contains(&self) {
            return None;
        }
        let mut rest = self;
        let mut roman = String::new();
        for RomanNumeral { value, letters } in ROMAN_NUMERALS {
            while let Some(less) = rest.checked_sub(value) {
                roman.push_str(letters);
                rest = less;
            }
        }
        Some(roman)
    }

    fn to_letters(self) -> Option<String> {
        let mut letters = Vec::new();
        let mut rest = self;
        while let Some(position) = rest.checked_sub(1) {
            letters.extend(('a'..='z').nth(usize::try_from(position % LETTER_COUNT).ok()?));
            rest = position / LETTER_COUNT;
        }
        (!letters.is_empty()).then(|| letters.iter().rev().collect())
    }
}
