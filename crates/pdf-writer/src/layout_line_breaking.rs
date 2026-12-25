//! Division of paragraphs into lines.

use crate::{
    color::ColorSpec, error::WriteResult, font::FontSet, layout_paragraph::Paragraph,
    shaped_text::ShapedText,
};

/// Part of a line in one style.
#[derive(Debug, Clone)]
pub struct LineRun {
    /// The shaped text.
    pub text: ShapedText,
    /// Its color.
    pub color: ColorSpec,
    /// The distance from the start of the line.
    pub x: f32,
}

/// One line of a paragraph.
#[derive(Debug, Clone)]
pub struct Line {
    /// The runs, in visual order.
    pub runs: Vec<LineRun>,
    /// The height above the baseline.
    pub ascent: f32,
    /// The depth below the baseline, as a negative value.
    pub descent: f32,
}

/// Divides paragraphs into lines.
#[expect(dead_code, reason = "not implemented yet")]
pub struct LineBreaker<'a> {
    /// The fonts text is shaped with.
    fonts: &'a FontSet,
    /// The width available to lines.
    width: f32,
}

impl<'a> LineBreaker<'a> {
    /// Creates a line breaker for lines of `width` points.
    #[must_use]
    pub fn new(fonts: &'a FontSet, width: f32) -> Self {
        Self { fonts, width }
    }

    /// Divides `paragraph` into aligned lines.
    ///
    /// # Errors
    /// Fails when a font is unknown or cannot be evaluated.
    #[expect(unused_variables, reason = "not implemented yet")]
    pub fn break_lines(&self, paragraph: &Paragraph) -> WriteResult<Vec<Line>> {
        todo!("resolve bidirectional runs, find Unicode break opportunities, shape and align")
    }
}
