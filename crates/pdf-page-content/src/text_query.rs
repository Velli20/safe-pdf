//! What to search text for.

use std::ops::Range;

use crate::ligature::Ligature;

/// Text to search for.
///
/// A space in it matches any gap between words.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextQuery {
    /// The text. Nothing matches an empty one.
    pub text: String,
    /// Whether upper and lower case letters differ. They do not by default, but do in
    /// [`Self::exact`].
    pub matches_case: bool,
    /// Whether matches next to a letter, digit or underscore are left out.
    pub whole_words: bool,
}

impl TextQuery {
    /// Searches for `text` as it is written, also within words.
    pub fn exact(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            matches_case: true,
            whole_words: false,
        }
    }

    /// The same query with the letters that its ligatures stand for.
    pub(crate) fn without_ligatures(&self) -> Self {
        let letters = |character| Ligature(character).letters();
        Self {
            text: self.text.chars().flat_map(letters).collect(),
            ..*self
        }
    }

    /// Prepares the search.
    pub(crate) fn needle(&self) -> Needle {
        // Several spaces match the same gap as one.
        let mut characters: Vec<char> = self.text.chars().collect();
        characters.dedup_by(|next, previous| next.is_whitespace() && previous.is_whitespace());
        Needle {
            characters,
            matches_case: self.matches_case,
            whole_words: self.whole_words,
        }
    }
}

/// A character of text that is searched.
pub(crate) trait SearchedCharacter {
    /// The character.
    fn character(&self) -> char;

    /// Whether it is a hyphen that divides a word between two rows. The word is found with and
    /// without it.
    fn divides_word(&self) -> bool {
        false
    }

    /// Whether it can be part of a word.
    fn is_in_word(&self) -> bool {
        self.character().is_alphanumeric() || self.character() == '_'
    }
}

/// A query that is ready to be compared with text.
pub(crate) struct Needle {
    /// The characters, without repeated spaces.
    characters: Vec<char>,
    /// Whether upper and lower case letters differ.
    matches_case: bool,
    /// Whether matches have to be whole words.
    whole_words: bool,
}

impl Needle {
    /// Where it occurs in `text`, without overlaps.
    pub(crate) fn occurrences(&self, text: &[impl SearchedCharacter]) -> Vec<Range<usize>> {
        let mut found = Vec::new();
        let mut start = 0_usize;
        while let Some(rest) = text.get(start..).filter(|rest| !rest.is_empty()) {
            let matched = self
                .matched_length(rest)
                .map(|length| start..start.saturating_add(length))
                .filter(|range| self.accepts(text, range));
            start = match matched {
                Some(range) => {
                    let end = range.end;
                    found.push(range);
                    end
                }
                None => start.saturating_add(1),
            };
        }
        found
    }

    /// The number of characters at the start of `text` that it matches.
    fn matched_length(&self, text: &[impl SearchedCharacter]) -> Option<usize> {
        let mut rest = text;
        for expected in &self.characters {
            // Matches do not start with a hyphen that they do not contain.
            if let Some((hyphen, after)) = rest.split_first()
                && hyphen.divides_word()
                && (rest.len() < text.len() || is_hyphen(*expected))
            {
                rest = after;
                if is_hyphen(*expected) {
                    continue;
                }
            }
            let length = if expected.is_whitespace() {
                rest.iter()
                    .take_while(|found| found.character().is_whitespace())
                    .count()
            } else {
                rest.first()
                    .is_some_and(|found| self.is_same(found.character(), *expected))
                    .into()
            };
            if length == 0 {
                return None;
            }
            rest = rest.get(length..)?;
        }
        let length = text.len().saturating_sub(rest.len());
        (length > 0).then_some(length)
    }

    /// Whether the characters `range` of `text` can be a match: when only whole words are, no part
    /// of a word adjoins them.
    fn accepts(&self, text: &[impl SearchedCharacter], range: &Range<usize>) -> bool {
        if !self.whole_words {
            return true;
        }
        let before = text.get(..range.start).unwrap_or_default();
        let after = text.get(range.end..).unwrap_or_default();
        let before = before.iter().rev().find(|next| !next.divides_word());
        let after = after.iter().find(|next| !next.divides_word());
        let mut neighbors = before.into_iter().chain(after);
        neighbors.all(|next| !next.is_in_word())
    }

    /// Whether two characters are the same to the query.
    fn is_same(&self, found: char, expected: char) -> bool {
        if found == expected {
            return true;
        }
        !self.matches_case && found.to_lowercase().eq(expected.to_lowercase())
    }
}

/// Whether `character` can divide a word at the end of a row.
pub(crate) fn is_hyphen(character: char) -> bool {
    matches!(character, '-' | '\u{AD}' | '\u{2010}')
}
