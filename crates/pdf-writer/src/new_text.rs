//! Text added to existing pages.

use pdf_font_embedding::{EmbeddedFont, FontSet};
use pdf_graphics::{Size, point::Point};
use pdf_object_writer::ObjectRef;
use pdf_structure::StructureRole;

use crate::{
    color::ColorSpec,
    content_canvas::ContentCanvas,
    divided_text::{FontRun, TextClusters},
    document_assets::DocumentAssets,
    error::{WriteError, WriteResult},
    layout_character::LayoutCharacter,
    layout_line_breaking::LineBreaker,
    layout_paragraph::{Paragraph, TextRun},
    layout_style::{ParagraphStyle, TextStyle},
    new_text_font::NewTextFont,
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
        self.log_fonts(canvas.assets())?;
        let fonts = &canvas.assets().fonts;
        let paragraph = self.to_paragraph(fonts)?;
        let lines = LineBreaker::new(fonts, size.width).break_lines(&paragraph)?;
        let mut top = size.height;
        for line in &lines {
            line.draw(Point::new(0.0, top - line.baseline()), canvas)?;
            top -= line.height;
        }
        Ok(())
    }

    /// The text as a paragraph, such as for a page header. `fonts` holds the fonts.
    ///
    /// # Errors
    /// Fails when a font is not in `fonts`, or none has some of the characters.
    pub fn to_paragraph(&self, fonts: &FontSet) -> WriteResult<Paragraph> {
        Ok(Paragraph {
            runs: self.runs(fonts)?,
            style: self.style.clone(),
            role: StructureRole::Paragraph,
            destination: None,
        })
    }

    /// The size of the text when lines are only broken at line breaks.
    ///
    /// # Errors
    /// Fails as [`Self::to_paragraph`] does.
    pub(crate) fn unbroken_size(&self, fonts: &FontSet) -> WriteResult<Size> {
        let paragraph = self.to_paragraph(fonts)?;
        let lines = LineBreaker::new(fonts, f32::MAX).break_lines(&paragraph)?;
        let width = lines.iter().map(|line| line.width).fold(0.0, f32::max);
        // A line that is exactly as wide as the space could be broken.
        Ok(Size::new(
            width + 1.0,
            lines.iter().map(|line| line.height).sum(),
        ))
    }

    /// The characters, with the marks on them, that none of the fonts has. `fonts` holds the
    /// fonts. Adding the text to a page fails when there are any.
    ///
    /// # Errors
    /// Fails when a font is not in `fonts`, or the text is too long.
    pub fn undrawable_characters(&self, fonts: &FontSet) -> WriteResult<String> {
        let mut undrawable = String::new();
        for cluster in self.text.clusters() {
            if self.font_for(cluster, None, fonts)?.is_none() {
                undrawable.push_str(cluster);
            }
        }
        Ok(undrawable)
    }

    /// Notes the fonts of the text if the document of `assets` is only changed to find out which
    /// ones are used.
    fn log_fonts(&self, assets: &mut DocumentAssets) -> WriteResult<()> {
        let Some(wanted) = self.fonts.first() else {
            return Ok(());
        };
        if assets.font_log.is_none() {
            return Ok(());
        }
        let fonts = &assets.fonts;
        let Some(wanted) = fonts.get(*wanted)?.program().traits() else {
            return Ok(());
        };
        let runs = self.runs(fonts)?;
        let shown = runs.iter().filter(|run| !run.text.trim().is_empty());
        let chosen = shown.map(|run| {
            let font = fonts.get(run.style.font)?;
            Ok(NewTextFont::embedded(&run.text, &wanted, font))
        });
        let chosen = chosen.collect::<WriteResult<Vec<_>>>()?;
        assets.font_log.get_or_insert_default().extend(chosen);
        Ok(())
    }

    /// Divides the text by the font that draws it.
    fn runs(&self, fonts: &FontSet) -> WriteResult<Vec<TextRun>> {
        let runs = FontRun::divide(&self.text, |cluster, previous| {
            self.font_for(cluster, previous.copied(), fonts)
        })?;
        let style = |font| TextStyle {
            font,
            size: self.size,
            color: self.color.clone(),
        };
        Ok(runs
            .into_iter()
            .map(|run| TextRun::new(run.text, style(run.font)))
            .collect())
    }

    /// The first font that has all of `cluster`, which follows `previous`.
    fn font_for(
        &self,
        cluster: &str,
        previous: Option<ObjectRef<EmbeddedFont>>,
        fonts: &FontSet,
    ) -> WriteResult<Option<ObjectRef<EmbeddedFont>>> {
        if cluster.chars().all(char::needs_no_glyph) {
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
