//! Appearance of laid-out text.

use pdf_font_embedding::{EmbeddedFont, FontSet, LineExtents, ShapedText};
use pdf_object_writer::ObjectRef;

use crate::{color::ColorSpec, error::WriteResult, layout_character::SOFT_HYPHEN};

/// The appearance of a run of text.
#[derive(Debug, Clone, PartialEq)]
pub struct TextStyle {
    /// The font.
    pub font: ObjectRef<EmbeddedFont>,
    /// The font size in points.
    pub size: f32,
    /// The color.
    pub color: ColorSpec,
}

impl TextStyle {
    /// How far lines of the font reach above and below the baseline at this size.
    ///
    /// # Errors
    /// Fails when the font is not one of `fonts` or cannot be evaluated.
    pub(crate) fn line_extents(&self, fonts: &FontSet) -> WriteResult<LineExtents> {
        Ok(fonts.get(self.font)?.program().line_extents(self.size)?)
    }

    /// The hyphen shown for a soft hyphen at the end of a line, which stands for that
    /// character.
    ///
    /// # Errors
    /// Fails when the font is not one of `fonts`.
    pub(crate) fn shape_hyphen(&self, fonts: &FontSet) -> WriteResult<ShapedText> {
        let mut hyphen = fonts.shape(self.font, self.size, "-")?;
        hyphen.text = SOFT_HYPHEN.to_string();
        for glyph in &mut hyphen.glyphs {
            glyph.cluster = 0..hyphen.text.len();
        }
        Ok(hyphen)
    }
}

/// How lines fill the width available to them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TextAlignment {
    /// Against the side the text starts from.
    #[default]
    Start,
    /// Centered.
    Center,
    /// Against the side the text ends at.
    End,
    /// Against the left side, whichever way the text runs.
    Left,
    /// Against the right side, whichever way the text runs.
    Right,
    /// Stretched to both sides by widening the spaces between words, except for the last line
    /// and those before a line break in the text.
    Justify,
}

/// The arrangement of a paragraph's lines.
#[derive(Debug, Clone, PartialEq)]
pub struct ParagraphStyle {
    /// How lines fill the width.
    pub alignment: TextAlignment,
    /// The distance between baselines, as a multiple of the font size.
    pub line_height: f32,
    /// The indent of the first line, in points.
    pub first_line_indent: f32,
    /// The space above, in points. It is dropped at the top of a page.
    pub space_before: f32,
    /// The space below, in points.
    pub space_after: f32,
    /// The fewest lines left alone at the bottom or top of a page.
    pub min_lines_together: usize,
}

impl Default for ParagraphStyle {
    fn default() -> Self {
        Self {
            alignment: TextAlignment::Start,
            line_height: 1.2,
            first_line_indent: 0.0,
            space_before: 0.0,
            space_after: 0.0,
            min_lines_together: 2,
        }
    }
}
