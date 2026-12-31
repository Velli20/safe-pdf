//! Searches in text that no page shows.

use std::ops::Range;

use crate::{
    ligature::Ligature,
    text_query::{SearchedCharacter, TextQuery},
};

/// A character of a string.
struct StringCharacter {
    /// The character, or a letter of the ligature that it is.
    character: char,
    /// The bytes of the whole character in the string.
    bytes: Range<usize>,
}

impl SearchedCharacter for StringCharacter {
    fn character(&self) -> char {
        self.character
    }
}

impl TextQuery {
    /// Where it occurs in `text`, as bytes, without overlaps. Ligatures are the same as the
    /// letters they stand for, and any white space is a space.
    #[must_use]
    pub fn occurrences_in(&self, text: &str) -> Vec<Range<usize>> {
        let characters: Vec<StringCharacter> = text
            .char_indices()
            .flat_map(|(start, character)| {
                let bytes = start..start.saturating_add(character.len_utf8());
                Ligature(character)
                    .letters()
                    .map(move |character| StringCharacter {
                        character,
                        bytes: bytes.clone(),
                    })
            })
            .collect();
        let found = self.without_ligatures().needle().occurrences(&characters);
        found
            .into_iter()
            .filter_map(|range| {
                let characters = characters.get(range)?;
                let (first, last) = (characters.first()?, characters.last()?);
                Some(first.bytes.start..last.bytes.end)
            })
            .collect()
    }

    /// Whether it occurs in `text`.
    #[must_use]
    pub fn occurs_in(&self, text: &str) -> bool {
        !self.occurrences_in(text).is_empty()
    }
}
