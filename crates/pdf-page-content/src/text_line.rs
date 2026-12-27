//! Lines of text.

use std::ops::Range;

use pdf_graphics::rect::Rect;

use crate::page_object::PageObjectId;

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

    /// Where `needle` occurs, without overlaps. A space in it matches any gap between words.
    pub(crate) fn occurrences(&self, needle: &[char]) -> Vec<Range<usize>> {
        let mut found = Vec::new();
        let mut start = 0_usize;
        while let Some(rest) = self.characters.get(start..).filter(|rest| !rest.is_empty()) {
            match matched_length(rest, needle) {
                Some(length) => {
                    let end = start.saturating_add(length);
                    found.push(start..end);
                    start = end;
                }
                None => start = start.saturating_add(1),
            }
        }
        found
    }
}

/// The number of characters at the start of `text` that `needle` matches.
fn matched_length(text: &[LineCharacter], needle: &[char]) -> Option<usize> {
    let mut rest = text;
    for expected in needle {
        let length = if expected.is_whitespace() {
            rest.iter()
                .take_while(|found| found.character.is_whitespace())
                .count()
        } else {
            rest.first()
                .is_some_and(|found| found.character == *expected)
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
