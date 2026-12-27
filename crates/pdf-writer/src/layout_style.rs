//! Appearance of laid-out text.

use pdf_font_embedding::EmbeddedFont;
use pdf_object_writer::ObjectRef;

use crate::color::ColorSpec;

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
