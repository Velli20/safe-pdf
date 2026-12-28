//! Text added to existing pages.

use pdf_font_embedding::{EmbeddedFont, FontSet};
use pdf_graphics::{Size, point::Point};
use pdf_object_writer::ObjectRef;
use unicode_script::{Script, UnicodeScript};

use crate::{
    color::ColorSpec,
    content_canvas::ContentCanvas,
    error::{WriteError, WriteResult},
    layout_character::LayoutCharacter,
    layout_line_breaking::LineBreaker,
    layout_paragraph::{Paragraph, TextRun},
    layout_style::{ParagraphStyle, TextStyle},
    structure_role::StructureRole,
};

/// Text to add to a page.
#[derive(Debug, Clone, PartialEq)]
pub struct NewText {
    /// The text. Line breaks in it are kept.
    pub text: String,
    /// The fonts to draw it with. Each character uses the first one that has it.
    pub fonts: Vec<ObjectRef<EmbeddedFont>>,
    /// The font size in points.
    pub size: f32,
    /// The color.
    pub color: ColorSpec,
    /// The arrangement of its lines. The space above and below is ignored.
    pub style: ParagraphStyle,
}

impl NewText {
    /// Draws the text in a box of `size` with its bottom left corner at the origin, from the top.
    ///
    /// # Errors
    /// Fails when the font size is not positive, a font is not one of the document, or none has
    /// some of the characters.
    pub(crate) fn draw(&self, size: Size, canvas: &mut ContentCanvas<'_>) -> WriteResult<()> {
        if !self.size.is_finite() || self.size <= 0.0 {
            return Err(WriteError::InvalidFontSize(self.size));
        }
        let fonts = &canvas.assets().fonts;
        let paragraph = Paragraph {
            runs: self.runs(fonts)?,
            style: self.style.clone(),
            role: StructureRole::Paragraph,
            destination: None,
        };
        let lines = LineBreaker::new(fonts, size.width).break_lines(&paragraph)?;
        let mut top = size.height;
        for line in &lines {
            line.draw(Point::new(0.0, top - line.baseline()), canvas)?;
            top -= line.height;
        }
        Ok(())
    }

    /// Divides the text by the font that draws it.
    fn runs(&self, fonts: &FontSet) -> WriteResult<Vec<TextRun>> {
        let mut runs: Vec<TextRun> = Vec::new();
        let mut undrawable = String::new();
        let mut rest = self.text.as_str();
        while !rest.is_empty() {
            let (cluster, others) = rest
                .split_at_checked(rest.cluster_len())
                .unwrap_or((rest, ""));
            rest = others;
            let Some(font) = self.font_for(cluster, runs.last(), fonts)? else {
                undrawable.push_str(cluster);
                continue;
            };
            if let Some(run) = runs.last_mut()
                && run.style.font == font
            {
                run.text.push_str(cluster);
                continue;
            }
            let style = TextStyle {
                font,
                size: self.size,
                color: self.color.clone(),
            };
            runs.push(TextRun::new(cluster, style));
        }
        if undrawable.is_empty() {
            return Ok(runs);
        }
        Err(WriteError::UndrawableText(undrawable))
    }

    /// The first font that has all of `cluster`, which follows `previous`.
    fn font_for(
        &self,
        cluster: &str,
        previous: Option<&TextRun>,
        fonts: &FontSet,
    ) -> WriteResult<Option<ObjectRef<EmbeddedFont>>> {
        if cluster.chars().all(char::needs_no_glyph) {
            let previous = previous.map(|run| run.style.font);
            return Ok(previous.or_else(|| self.fonts.first().copied()));
        }
        for font in &self.fonts {
            // Shaping also finds a glyph for a letter and its accent together.
            if fonts.shape(*font, self.size, cluster)?.is_complete() {
                return Ok(Some(*font));
            }
        }
        Ok(None)
    }
}

/// Division of text into characters with their marks.
trait TextClusters {
    /// The length of the first character with the marks on it, in bytes.
    fn cluster_len(&self) -> usize;
}

impl TextClusters for str {
    fn cluster_len(&self) -> usize {
        let marks = self.char_indices().skip(1);
        let mut others = marks.skip_while(|(_, character)| character.script() == Script::Inherited);
        others.next().map_or(self.len(), |(start, _)| start)
    }
}
