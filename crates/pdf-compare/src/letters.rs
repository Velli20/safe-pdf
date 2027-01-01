//! The letters of words, as they are compared.

use unicode_normalization::UnicodeNormalization;

/// The hyphen that is only shown where it divides a word at the end of a line.
const SOFT_HYPHEN: char = '\u{AD}';

/// The text of a word on a page.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Letters<'a>(pub(crate) &'a str);

impl Letters<'_> {
    /// The text without what cannot be seen: characters without width are left out, hyphens are
    /// the same character, and accents are part of their letter.
    pub(crate) fn normalized(self) -> String {
        self.0
            .chars()
            .filter(|character| !matches!(*character, SOFT_HYPHEN | '\u{200B}' | '\u{FEFF}'))
            .map(|character| match character {
                '\u{2010}' | '\u{2011}' => '-',
                _ => character,
            })
            .nfc()
            .collect()
    }

    /// Whether the last character is a hyphen that can divide the word at the end of a line, and
    /// not a dash.
    pub(crate) fn ends_with_hyphen(self) -> bool {
        let is_hyphen = |character| matches!(character, '-' | '\u{2010}' | SOFT_HYPHEN);
        self.0.ends_with(is_hyphen) && !self.0.chars().all(is_hyphen)
    }
}

/// Leaves out the hyphens between letters, which a word that is divided at the end of a line can
/// have or not.
pub(crate) fn without_inner_hyphens(word: &str) -> String {
    let mut before: Option<char> = None;
    let mut characters = word.chars().peekable();
    let mut result = String::with_capacity(word.len());
    while let Some(character) = characters.next() {
        let is_inner = character == '-'
            && before.is_some_and(char::is_alphabetic)
            && characters.peek().copied().is_some_and(char::is_alphabetic);
        if !is_inner {
            result.push(character);
        }
        before = Some(character);
    }
    result
}
