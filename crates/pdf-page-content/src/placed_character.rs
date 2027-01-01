//! Characters to search with where they come from.

use crate::{ligature::Ligature, text_query::SearchedCharacter};

/// A character, or a letter of the ligature that it is.
pub(crate) struct PlacedCharacter<T> {
    /// The character.
    character: char,
    /// Where the whole character is.
    pub(crate) place: T,
}

impl<T: Clone> PlacedCharacter<T> {
    /// `character` at `place`, as letters when it is a ligature.
    pub(crate) fn letters(character: char, place: T) -> impl Iterator<Item = Self> {
        let letters = Ligature(character).letters();
        letters.map(move |character| Self {
            character,
            place: place.clone(),
        })
    }
}

impl<T> SearchedCharacter for PlacedCharacter<T> {
    fn character(&self) -> char {
        self.character
    }
}
