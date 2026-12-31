//! Text of an object that is laid out again.

use std::ops::Range;

use pdf_graphics::point::Point;

use crate::replacement_fonts::PreparedText;

/// The text of an object after it was laid out again.
#[derive(Debug, Clone)]
pub(crate) struct ObjectLayout {
    /// The parts that are shown. Glyphs that are in none of them are removed.
    pub(crate) parts: Vec<PlacedText>,
    /// Whether it no longer shows the same text.
    pub(crate) changes_text: bool,
}

/// Part of the text of an object and where it is shown.
#[derive(Debug, Clone)]
pub(crate) struct PlacedText {
    /// What is shown.
    pub(crate) content: PlacedContent,
    /// Where it starts on its baseline, in page space.
    pub(crate) start: Point,
}

/// What a [`PlacedText`] shows.
#[derive(Debug, Clone)]
pub(crate) enum PlacedContent {
    /// Glyphs of the object, with the distances between them.
    Kept {
        /// The glyphs.
        glyphs: Range<usize>,
        /// How far they move from where they were, in page space.
        distance: Point,
    },
    /// New text.
    New(PreparedText),
}
