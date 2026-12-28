//! What to search text for.

use std::ops::Range;

use crate::{ligature::Ligature, text_line::LineCharacter};

/// Text to search for.
///
/// A space in it matches any gap between words.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextQuery {
    /// The text. Nothing matches an empty one.
    pub text: String,
    /// Whether upper and lower case letters differ.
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

/// A query that is ready to be compared with lines.
pub(crate) struct Needle {
    /// The characters, without repeated spaces.
    characters: Vec<char>,
    /// Whether upper and lower case letters differ.
    matches_case: bool,
    /// Whether matches have to be whole words.
    whole_words: bool,
}

impl Needle {
    /// Where it occurs in the characters of a line, without overlaps.
    pub(crate) fn occurrences(&self, line: &[LineCharacter]) -> Vec<Range<usize>> {
        let mut found = Vec::new();
        let mut start = 0_usize;
        while let Some(rest) = line.get(start..).filter(|rest| !rest.is_empty()) {
            let matched = self
                .matched_length(rest)
                .map(|length| start..start.saturating_add(length))
                .filter(|range| !self.whole_words || is_separate(line, range));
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
    fn matched_length(&self, text: &[LineCharacter]) -> Option<usize> {
        let mut rest = text;
        for expected in &self.characters {
            let length = if expected.is_whitespace() {
                rest.iter()
                    .take_while(|found| found.character.is_whitespace())
                    .count()
            } else {
                rest.first()
                    .is_some_and(|found| self.is_same(found.character, *expected))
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

    /// Whether two characters are the same to the query.
    fn is_same(&self, found: char, expected: char) -> bool {
        if found == expected {
            return true;
        }
        !self.matches_case && found.to_lowercase().eq(expected.to_lowercase())
    }
}

/// Whether no part of a word adjoins `range` in `line`.
fn is_separate(line: &[LineCharacter], range: &Range<usize>) -> bool {
    let before = range.start.checked_sub(1).and_then(|index| line.get(index));
    let after = line.get(range.end);
    let mut neighbors = before.into_iter().chain(after);
    neighbors.all(|next| !next.character.is_alphanumeric() && next.character != '_')
}
