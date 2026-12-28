//! Lines of text.

use std::ops::Range;

use pdf_graphics::rect::Rect;

use crate::{ligature::Ligature, page_object::PageObjectId};

/// Text on one baseline without wide gaps, which may be divided between several text objects.
#[derive(Debug, Clone, Default)]
pub struct TextLine {
    /// The text objects that form the line, in reading order.
    pub objects: Vec<PageObjectId>,
    /// The text.
    pub characters: Vec<LineCharacter>,
    /// The extent in page space; `None` when nothing of it can be seen.
    pub bounds: Option<Rect>,
}

/// A character of a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineCharacter {
    /// The character. A glyph with unknown meaning is U+FFFD.
    pub character: char,
    /// The glyph that shows it; `None` for a space that is only a gap.
    pub glyph: Option<GlyphPosition>,
}

/// The place of a glyph among the objects of a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlyphPosition {
    /// The text object.
    pub object: PageObjectId,
    /// The index among its glyphs.
    pub glyph: usize,
}

/// Part of a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextSpan {
    /// The index of the line.
    pub line: usize,
    /// The characters of the line.
    pub characters: Range<usize>,
}

impl TextLine {
    /// The text of the line.
    #[must_use]
    pub fn text(&self) -> String {
        self.characters
            .iter()
            .map(|character| character.character)
            .collect()
    }

    /// The text of the characters `range`; `None` when the line does not have them.
    pub(crate) fn text_in(&self, range: Range<usize>) -> Option<String> {
        let characters = self.characters.get(range)?;
        Some(characters.iter().map(|found| found.character).collect())
    }

    /// Whether no part of a word adjoins the characters `range`.
    pub(crate) fn is_separate(&self, range: &Range<usize>) -> bool {
        let before = range.start.checked_sub(1);
        let before = before.and_then(|index| self.characters.get(index));
        let after = self.characters.get(range.end);
        let mut neighbors = before.into_iter().chain(after);
        neighbors.all(|next| !next.character.is_alphanumeric() && next.character != '_')
    }

    /// The same line with the letters that its ligatures stand for.
    pub(crate) fn without_ligatures(mut self) -> Self {
        let letters = |found: LineCharacter| {
            let letters = Ligature(found.character).letters();
            letters.map(move |character| LineCharacter { character, ..found })
        };
        self.characters = self.characters.into_iter().flat_map(letters).collect();
        self
    }

    /// The character after the empty span `span`, if the span is within the glyph that shows it,
    /// as in a ligature.
    #[must_use]
    pub fn split_by_insertion(&self, span: &TextSpan) -> Option<char> {
        if !span.characters.is_empty() {
            return None;
        }
        let next = self.characters.get(span.characters.start)?;
        let previous = self.characters.get(span.characters.start.checked_sub(1)?)?;
        let is_split = next.glyph.is_some() && next.glyph == previous.glyph;
        is_split.then_some(next.character)
    }
}
