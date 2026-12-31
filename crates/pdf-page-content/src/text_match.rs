//! Text that a search found.

use std::ops::Range;

use pdf_graphics::quad::Quad;

/// How many characters a match tells of the text on each side of it.
const CONTEXT_LENGTH: usize = 40;

/// A place where searched text occurs on a page.
#[derive(Debug, Clone, PartialEq)]
pub struct TextMatch {
    /// The text on the page, with the letters that ligatures stand for.
    pub text: String,
    /// The text before it on its line, or in its paragraph when that was searched, shortened to
    /// the nearest characters.
    pub before: String,
    /// The text after it on its line, shortened likewise.
    pub after: String,
    /// The areas it covers in page space, in reading order. They turn with the text. There is one
    /// for each text object that shows part of it, or in a paragraph for each row.
    pub quads: Vec<Quad>,
}

impl TextMatch {
    /// Describes the characters `range`, which cover `quads`, of a text of `length` characters.
    /// `text_in` returns the text of a range of them.
    pub(crate) fn new(
        range: Range<usize>,
        length: usize,
        quads: Vec<Quad>,
        text_in: impl Fn(Range<usize>) -> Option<String>,
    ) -> Option<Self> {
        let before = range.start.saturating_sub(CONTEXT_LENGTH)..range.start;
        let after_end = range.end.saturating_add(CONTEXT_LENGTH);
        let after = range.end..after_end.min(length);
        Some(Self {
            text: text_in(range)?,
            before: text_in(before)?,
            after: text_in(after)?,
            quads,
        })
    }
}
