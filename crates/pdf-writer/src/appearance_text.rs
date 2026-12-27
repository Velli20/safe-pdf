//! Text in generated appearances.

use pdf_annotation_core::style::Alignment;
use pdf_font_embedding::EmbeddedFont;
use pdf_graphics::{color::Color, point::Point, rect::Rect};
use pdf_object_writer::ObjectRef;

use crate::{
    content_canvas::ContentCanvas,
    error::{WriteError, WriteResult},
    layout_character::LayoutCharacter,
    layout_line_breaking::LineBreaker,
    layout_paragraph::Paragraph,
    layout_style::{TextAlignment, TextStyle},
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
        let style = TextStyle {
            font,
            size: self.size,
            color: self.color.into(),
        };
        let fonts = &canvas.assets().fonts;
        let extents = fonts.get(font)?.program().line_extents(self.size)?;
        // The bottom edge of a rectangle is the one with the greater y.
        let (text, width, top) = match self.placement {
            TextPlacement::Wrapped => (
                self.text.to_owned(),
                self.bounds.width(),
                self.bounds.bottom,
            ),
            TextPlacement::SingleLine => {
                let above = (self.bounds.height() - extents.height()) / 2.0;
                (
                    self.text.replace(char::ends_line, " "),
                    f32::INFINITY,
                    self.bounds.bottom - above,
                )
            }
        };
        let mut paragraph = Paragraph::new(text, style);
        // The lines are placed below, since the alignment does not depend on the direction.
        paragraph.style.alignment = TextAlignment::Left;
        let lines = LineBreaker::new(fonts, width).break_lines(&paragraph)?;
        let mut baseline = top - extents.ascent;
        for line in &lines {
            line.draw(Point::new(self.line_start(line.width), baseline), canvas)?;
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
