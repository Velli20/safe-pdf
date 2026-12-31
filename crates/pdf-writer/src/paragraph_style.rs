//! The look of parts of a paragraph.

use std::ops::Range;

use pdf_font::FontWeight;
use pdf_font_embedding::EmbeddedFont;
use pdf_graphics::TextAlignment;
use pdf_object_writer::ObjectRef;
use pdf_page_content::ParagraphText;

use crate::{
    color::ColorSpec,
    error::{WriteError, WriteResult},
    paragraph_edit::ParagraphReplacement,
};

/// The font that existing text is drawn in instead of its own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TextFace {
    /// An embedded font of the document. Characters it lacks keep their font.
    Embedded(ObjectRef<EmbeddedFont>),
    /// The font of the same family in this weight, if the page uses it and it has the characters.
    /// Otherwise a standard font that viewers supply, which is of the same kind but can look
    /// different. Text that already has the weight stays as it is.
    Weight(FontWeight),
}

/// The look of characters. What is `None` stays as it is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CharacterStyle {
    /// The font.
    pub face: Option<TextFace>,
    /// The size on the page, in points.
    pub size: Option<f32>,
    /// The color. Text that is only drawn as an outline gets it for the outline.
    pub color: Option<ColorSpec>,
}

/// A new look of part of a paragraph.
#[derive(Debug, Clone, PartialEq)]
pub struct StyledCharacters {
    /// The characters, among those of the [`ParagraphText`].
    pub characters: Range<usize>,
    /// Their look.
    pub style: CharacterStyle,
}

/// Changes to one paragraph, which are made together.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParagraphChanges {
    /// New text. It gets the look of what it replaces, with the changes to that.
    pub replacements: Vec<ParagraphReplacement>,
    /// New looks of characters, which are given by their places before the replacements.
    pub styles: Vec<StyledCharacters>,
    /// How the rows fill the width. A paragraph of one row fills that of its column.
    pub alignment: Option<TextAlignment>,
    /// The distance between baselines, in points.
    pub line_spacing: Option<f32>,
}

/// How a character differs from how it was drawn before.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Look<'a> {
    /// The factor it grows by.
    pub(crate) scale: f32,
    /// Its new color.
    pub(crate) color: Option<&'a ColorSpec>,
}

impl CharacterStyle {
    /// Whether it changes how much space characters take.
    pub(crate) fn moves_text(&self) -> bool {
        self.face.is_some() || self.size.is_some()
    }

    /// The change to characters of the font size `size`, apart from their font.
    pub(crate) fn look(&self, size: f32) -> Look<'_> {
        let scale = self.size.map_or(1.0, |new| new / size);
        Look {
            scale: if scale.is_finite() { scale } else { 1.0 },
            color: self.color.as_ref(),
        }
    }
}

impl Look<'_> {
    /// That of characters that stay as they are.
    pub(crate) const UNCHANGED: Self = Self {
        scale: 1.0,
        color: None,
    };
}

impl StyledCharacters {
    /// The same style for whole glyphs of `paragraph`, and for whole words where a new font can
    /// change the form of letters. `None` when it changes nothing.
    ///
    /// # Errors
    /// Fails when there are no such characters, their size is not positive, or they are part of a
    /// list marker that would need more space.
    pub(crate) fn within(&self, paragraph: &ParagraphText) -> WriteResult<Option<Self>> {
        let Self { characters, style } = self;
        if paragraph.characters.get(characters.clone()).is_none() {
            return Err(WriteError::UnknownText);
        }
        if let Some(size) = style.size.filter(|size| !size.is_finite() || *size <= 0.0) {
            return Err(WriteError::InvalidFontSize(size));
        }
        if characters.is_empty() || *style == CharacterStyle::default() {
            return Ok(None);
        }
        let mut characters = paragraph.whole_glyphs(characters);
        if style.face.is_some() {
            characters = characters.with_joined_letters(paragraph);
        }
        if style.moves_text() && characters.start < paragraph.text_start {
            return Err(WriteError::UneditableObject("it is a list marker"));
        }
        Ok(Some(Self {
            characters,
            style: style.clone(),
        }))
    }
}

/// Characters of a paragraph that are drawn again.
pub(crate) trait RedrawnCharacters {
    /// The range with the letters next to it that are joined to it, whose form can change.
    fn with_joined_letters(self, paragraph: &ParagraphText) -> Self;
}

impl RedrawnCharacters for Range<usize> {
    fn with_joined_letters(self, paragraph: &ParagraphText) -> Self {
        use crate::joined_script::ContextualForm;
        let joins = |index: usize| {
            let found = paragraph.characters.get(index);
            found.is_some_and(|found| found.character.joins_neighbors())
        };
        let Self { mut start, mut end } = self;
        while start > paragraph.text_start && joins(start.saturating_sub(1)) {
            start = start.saturating_sub(1);
        }
        while joins(end) {
            end = end.saturating_add(1);
        }
        start..end
    }
}
