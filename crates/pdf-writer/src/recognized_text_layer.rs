//! Drawing recognized text so that it is found, selected and copied, but not seen.

use pdf_content_stream_operators::{PdfTextItem, variants::PdfOperatorVariant};
use pdf_font_embedding::GlyphlessFont;
use pdf_graphics::{DisplayedBox, TextRenderingMode, transform::Transform};
use pdf_object_reader::{inline_bytes::InlineBytes, pdf_name::PdfName};

use crate::{
    content_builder::ContentBuilder,
    error::{WriteError, WriteResult},
    recognized_line_layout::{PlacedRecognition, RecognizedLineLayout},
    recognized_text::RecognizedText,
};

/// The lines of a recognized text on a page.
pub(crate) struct RecognizedTextLayer {
    /// The lines with words.
    lines: Vec<RecognizedLineLayout>,
}

impl RecognizedTextLayer {
    /// Places `text` on a page displayed as `displayed`.
    ///
    /// # Errors
    /// Fails when the size of the image is not positive or a position is not finite.
    pub(crate) fn new(text: &RecognizedText, displayed: &DisplayedBox) -> WriteResult<Self> {
        let image = text.image_size;
        let is_usable = [image.width, image.height]
            .iter()
            .all(|edge| edge.is_finite() && *edge > 0.0);
        if !is_usable {
            return Err(WriteError::InvalidPlacement);
        }
        let size = displayed.size();
        let to_displayed = Transform::from_row(
            size.width / image.width,
            0.0,
            0.0,
            -size.height / image.height,
            0.0,
            size.height,
        );
        let to_page = displayed.matrix().post_concatenated(&to_displayed);
        let mut lines = Vec::with_capacity(text.lines.len());
        for line in &text.lines {
            lines.extend(RecognizedLineLayout::new(line, &to_page)?);
        }
        Ok(Self { lines })
    }

    /// The number of words.
    pub(crate) fn word_count(&self) -> usize {
        self.lines.iter().map(|line| line.words.len()).sum()
    }

    /// Draws the lines with `font`, which the resources call `name`. The caller restores the
    /// graphics state.
    ///
    /// # Errors
    /// Fails when the font has no more codes.
    pub(crate) fn draw(
        &self,
        name: &PdfName,
        font: &mut GlyphlessFont,
        content: &mut ContentBuilder,
    ) -> WriteResult<()> {
        content.push(PdfOperatorVariant::BeginText);
        content.push(PdfOperatorVariant::SetRenderingMode {
            mode: TextRenderingMode::Invisible,
        });
        for line in &self.lines {
            line.draw(name, font, content)?;
        }
        content.push(PdfOperatorVariant::EndText);
        Ok(())
    }
}

impl RecognizedLineLayout {
    /// Draws the words within a text object.
    fn draw(
        &self,
        name: &PdfName,
        font: &mut GlyphlessFont,
        content: &mut ContentBuilder,
    ) -> WriteResult<()> {
        let size = (self.top - self.bottom) / (GlyphlessFont::ASCENT + GlyphlessFont::DESCENT);
        let baseline = self.bottom + GlyphlessFont::DESCENT * size;
        let mut position = self.words.first().map_or(0.0, |word| word.start);
        let start = Transform::from_translate(position, baseline);
        content.push(PdfOperatorVariant::SetFont {
            name: name.clone(),
            size,
        });
        content.push(PdfOperatorVariant::SetTextMatrix {
            matrix: self.line_to_page.post_concatenated(&start),
        });
        for word in &self.words {
            if word.start != position {
                content.push(PdfOperatorVariant::MoveTextPosition {
                    tx: word.start - position,
                    ty: 0.0,
                });
                position = word.start;
            }
            word.draw(size, font, content)?;
        }
        Ok(())
    }
}

impl PlacedRecognition {
    /// Shows the word, and the space after it, stretched to their widths.
    fn draw(
        &self,
        size: f32,
        font: &mut GlyphlessFont,
        content: &mut ContentBuilder,
    ) -> WriteResult<()> {
        let clusters = self.clusters.iter().map(String::as_str);
        content.show_stretched(clusters, self.width / size, font)?;
        if let Some(space) = self.space {
            content.show_stretched([" "].into_iter(), space / size, font)?;
        }
        Ok(())
    }
}

impl ContentBuilder {
    /// Shows `clusters` in the font and size in effect, stretched to `width` in ems.
    fn show_stretched<'a>(
        &mut self,
        clusters: impl Iterator<Item = &'a str>,
        width: f32,
        font: &mut GlyphlessFont,
    ) -> WriteResult<()> {
        const PERCENT: f32 = 100.0;

        let mut codes = Vec::new();
        let mut advance = 0.0;
        for cluster in clusters {
            let glyph = font.encode(cluster)?;
            codes.extend_from_slice(&glyph.code.to_be_bytes());
            advance += glyph.advance;
        }
        if codes.is_empty() {
            return Ok(());
        }
        self.push(PdfOperatorVariant::SetHorizontalScaling {
            scale: width / advance * PERCENT,
        });
        self.push(PdfOperatorVariant::ShowText {
            text: PdfTextItem::Text(InlineBytes::from_bytes(&codes)),
        });
        Ok(())
    }
}
