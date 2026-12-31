//! Text of a paragraph that is shown again in another font.

use pdf_page_content::{ParagraphCharacter, PlacedGlyph, TextObject};
use unicode_bidi::Level;

use crate::{
    joined_script::ContextualForm,
    paragraph_style::{CharacterStyle, TextFace},
};

/// Consecutive characters that look the same and get the same new look.
pub(crate) struct RefacedText<'a> {
    /// The characters.
    pub(crate) text: String,
    /// The glyph of the first one.
    pub(crate) model: PlacedGlyph,
    /// The text that it is part of.
    like: &'a TextObject,
    /// The new look.
    pub(crate) style: &'a CharacterStyle,
    /// The embedding level.
    pub(crate) level: Level,
}

impl<'a> RefacedText<'a> {
    /// Starts with `found`, which `like` shows and which gets the look `style`. `None` when it is
    /// not shown again, since no glyph shows it or it has the font already.
    pub(crate) fn new(
        found: &ParagraphCharacter,
        like: &'a TextObject,
        style: &'a CharacterStyle,
        level: Level,
    ) -> Option<Self> {
        let model = found.glyph?;
        if let TextFace::Weight(weight) = style.face?
            && like.font.as_ref()?.handle.spec().style().weight == weight
        {
            return None;
        }
        Some(Self {
            text: found.character.to_string(),
            model,
            like,
            style,
            level,
        })
    }

    /// Adds the characters of `next` if they look the same, and returns `next` otherwise.
    pub(crate) fn append(&mut self, next: Self) -> Option<Self> {
        let is_same_style = std::ptr::eq(self.style, next.style) && self.level == next.level;
        let is_joined = next.text.chars().all(char::joins_neighbors);
        if !is_same_style || !(is_joined || self.looks_like(&next)) {
            return Some(next);
        }
        self.text.push_str(&next.text);
        None
    }

    /// Whether the text of `next` was drawn the same way before.
    fn looks_like(&self, next: &Self) -> bool {
        if self.model.position.object == next.model.position.object {
            return true;
        }
        let font = |text: &TextObject| text.font.as_ref().map(|font| font.operator);
        // Text on one baseline is only drawn as part of the first object if nothing tells them
        // apart but their place.
        font(self.like) == font(next.like)
            && self.like.parameters == next.like.parameters
            && self.like.rendering_mode == next.like.rendering_mode
            && self.like.start.matrix.linear() == next.like.start.matrix.linear()
    }
}
