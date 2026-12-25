//! Text in generated appearances.
//!
//! Lines are broken at spaces only, and each runs in the one direction its script decides.
//! [`LineBreaker`](crate::LineBreaker) will lift both limits.

use pdf_annotation_core::style::Alignment;
use pdf_graphics::{color::Color, point::Point, rect::Rect};

use crate::{
    content_canvas::ContentCanvas,
    error::{WriteError, WriteResult},
    font::EmbeddedFont,
    object_ref::ObjectRef,
    shaped_text::ShapedText,
};

/// Where text is placed vertically.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextPlacement {
    /// Broken into lines that fit the width, starting at the top.
    Wrapped,
    /// One line, centered vertically.
    SingleLine,
}

/// Text laid out in a box.
pub(crate) struct AppearanceText<'a> {
    /// The text.
    pub(crate) text: &'a str,
    /// The font, which is only needed when there is text.
    pub(crate) font: Option<ObjectRef<EmbeddedFont>>,
    /// The font size.
    pub(crate) size: f32,
    /// The color.
    pub(crate) color: Color,
    /// Where lines are placed horizontally.
    pub(crate) alignment: Alignment,
    /// Where lines are placed vertically.
    pub(crate) placement: TextPlacement,
    /// The box, in page coordinates.
    pub(crate) bounds: Rect,
}

impl AppearanceText<'_> {
    /// Draws the text.
    ///
    /// # Errors
    /// Fails when there is text but no font, or the font cannot shape it.
    pub(crate) fn draw(&self, canvas: &mut ContentCanvas<'_>) -> WriteResult<()> {
        if self.text.is_empty() {
            return Ok(());
        }
        let font = self.font.ok_or(WriteError::MissingAnnotationFont)?;
        let extents = canvas
            .assets()
            .fonts
            .get(font)?
            .program()
            .line_extents(self.size)?;
        let shaper = LineShaper {
            font,
            size: self.size,
            width: self.bounds.width(),
        };
        // The bottom edge of a rectangle is the one with the greater y.
        let (lines, top) = match self.placement {
            TextPlacement::Wrapped => (shaper.wrap(self.text, canvas)?, self.bounds.bottom),
            TextPlacement::SingleLine => {
                let above = (self.bounds.height() - extents.height()) / 2.0;
                let line = shaper.shape(self.text, canvas)?;
                (vec![line], self.bounds.bottom - above)
            }
        };
        let mut baseline = top - extents.ascent;
        let color = self.color.into();
        for line in &lines {
            let origin = Point::new(self.line_start(line.width()), baseline);
            canvas.draw_text(line, origin, &color)?;
            baseline -= extents.height();
        }
        Ok(())
    }

    /// Where a line of the width `width` starts.
    fn line_start(&self, width: f32) -> f32 {
        let free = self.bounds.width() - width;
        match self.alignment {
            Alignment::Left => self.bounds.left,
            Alignment::Center => self.bounds.left + free / 2.0,
            Alignment::Right => self.bounds.left + free,
        }
    }
}

/// Shapes text and breaks it into lines.
struct LineShaper {
    /// The font.
    font: ObjectRef<EmbeddedFont>,
    /// The font size.
    size: f32,
    /// The width lines have to fit.
    width: f32,
}

impl LineShaper {
    /// Shapes `text` as one line.
    fn shape(&self, text: &str, canvas: &mut ContentCanvas<'_>) -> WriteResult<ShapedText> {
        canvas.assets().shape(self.font, self.size, text)
    }

    /// Breaks `text` where it has line breaks, and at spaces where a line would become too
    /// wide.
    fn wrap(&self, text: &str, canvas: &mut ContentCanvas<'_>) -> WriteResult<Vec<ShapedText>> {
        let mut lines = Vec::new();
        for paragraph in text.replace("\r\n", "\n").split(['\r', '\n']) {
            self.wrap_paragraph(paragraph, &mut lines, canvas)?;
        }
        Ok(lines)
    }

    /// Appends the lines of `paragraph` to `lines`. A word wider than a line gets one of its
    /// own.
    fn wrap_paragraph(
        &self,
        paragraph: &str,
        lines: &mut Vec<ShapedText>,
        canvas: &mut ContentCanvas<'_>,
    ) -> WriteResult<()> {
        let mut line = String::new();
        let mut line_width = 0.0;
        for word in paragraph.split_inclusive(' ') {
            let word_width = self.shape(word.trim_end_matches(' '), canvas)?.width();
            if !line.is_empty() && line_width + word_width > self.width {
                lines.push(self.shape(line.trim_end_matches(' '), canvas)?);
                line.clear();
                line_width = 0.0;
            }
            line.push_str(word);
            line_width += self.shape(word, canvas)?.width();
        }
        lines.push(self.shape(line.trim_end_matches(' '), canvas)?);
        Ok(())
    }
}
