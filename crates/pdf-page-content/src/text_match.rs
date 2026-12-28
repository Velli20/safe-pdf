//! Text that a search found.

use pdf_graphics::quad::Quad;

/// A place where searched text occurs on a page.
#[derive(Debug, Clone, PartialEq)]
pub struct TextMatch {
    /// The text on the page, with the letters that ligatures stand for.
    pub text: String,
    /// The text before it on its line, shortened to the nearest characters.
    pub before: String,
    /// The text after it on its line, shortened likewise.
    pub after: String,
    /// The areas it covers in page space, in reading order. They turn with the text. There is one
    /// for each text object that shows part of it.
    pub quads: Vec<Quad>,
}
