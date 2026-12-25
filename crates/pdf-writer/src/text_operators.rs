//! The operators that show shaped text.

use std::mem;

use pdf_content_stream_operators::{
    PdfTextItem,
    marked_content_operators::{BeginMarkedContentWithProps, MarkedContentProperties},
    variants::PdfOperatorVariant,
};
use pdf_object_reader::{
    dictionary::Dictionary, inline_bytes::InlineBytes, pdf_name::PdfName, pdf_string::PdfString,
    string_kind::StringKind, text_string,
};

use crate::{
    content_builder::ContentBuilder,
    error::WriteResult,
    font::EmbeddedFont,
    font_program::GLYPH_SPACE_UNITS,
    shaped_text::{ShapedGlyph, ShapedText, TextCluster},
};

/// The smallest displacement worth writing, in thousandths of the font size. Smaller ones
/// are rounding errors.
const SMALLEST_ADJUSTMENT: f32 = 0.05;

/// Appends the operators that show text, within a text object whose font and matrix are set.
pub(crate) struct TextOperators<'a> {
    /// Receives the operators.
    content: &'a mut ContentBuilder,
    /// The font, which knows the text its glyphs convey.
    font: &'a EmbeddedFont,
    /// The font size.
    size: f32,
    /// Where the next glyph belongs, in user space units from the start of the text.
    position: f32,
    /// Where viewers place the next glyph.
    shown_position: f32,
    /// The rise in effect.
    rise: f32,
    /// The strings and adjustments not written yet.
    items: Vec<PdfTextItem>,
    /// The codes that follow `items`.
    codes: Vec<u8>,
}

impl<'a> TextOperators<'a> {
    /// Starts at the origin of the text matrix.
    pub(crate) fn new(content: &'a mut ContentBuilder, font: &'a EmbeddedFont, size: f32) -> Self {
        Self {
            content,
            font,
            size,
            position: 0.0,
            shown_position: 0.0,
            rise: 0.0,
            items: Vec::new(),
            codes: Vec::new(),
        }
    }

    /// Shows `text`.
    pub(crate) fn show(mut self, text: &ShapedText) -> WriteResult<()> {
        for cluster in text.clusters() {
            if self.font.usage().conveys(&cluster) {
                self.show_glyphs(cluster.glyphs)?;
            } else {
                self.show_replaced(&cluster)?;
            }
        }
        self.flush();
        Ok(())
    }

    /// Shows a cluster whose glyphs do not convey its text, and states the text instead.
    fn show_replaced(&mut self, cluster: &TextCluster<'_>) -> WriteResult<()> {
        self.flush();
        let text = PdfString::from(text_string::encode(cluster.text), StringKind::Literal);
        let properties = Dictionary::from_entries([(b"ActualText", text)]);
        self.content
            .push(PdfOperatorVariant::BeginMarkedContentWithProps(
                BeginMarkedContentWithProps::new(
                    PdfName::from(b"Span"),
                    Some(MarkedContentProperties::Inline(properties)),
                ),
            ));
        let result = self.show_glyphs(cluster.glyphs);
        self.flush();
        self.content.push(PdfOperatorVariant::EndMarkedContent);
        result
    }

    /// Shows glyphs at their positions.
    fn show_glyphs(&mut self, glyphs: &[ShapedGlyph]) -> WriteResult<()> {
        for glyph in glyphs {
            self.set_rise(glyph.offset.y);
            self.move_to(self.position + glyph.offset.x);
            let code = self.font.program().code(glyph.glyph)?;
            self.codes.extend_from_slice(&code.to_be_bytes());
            self.shown_position +=
                self.font.program().advance(glyph.glyph) * self.size / GLYPH_SPACE_UNITS;
            self.position += glyph.advance;
        }
        Ok(())
    }

    /// Moves the next glyph to `target`, if viewers would place it elsewhere.
    fn move_to(&mut self, target: f32) {
        // Adjustments are subtracted from the position.
        let adjustment = (self.shown_position - target) * GLYPH_SPACE_UNITS / self.size;
        if adjustment.abs() > SMALLEST_ADJUSTMENT {
            self.end_string();
            self.items.push(PdfTextItem::Adjustment(adjustment));
            self.shown_position = target;
        }
    }

    /// Raises the glyphs that follow by `rise`.
    fn set_rise(&mut self, rise: f32) {
        if rise != self.rise {
            self.flush();
            self.content.push(PdfOperatorVariant::SetTextRise { rise });
            self.rise = rise;
        }
    }

    /// Moves the collected codes into a string.
    fn end_string(&mut self) {
        if !self.codes.is_empty() {
            let string = InlineBytes::from_bytes(&self.codes);
            self.items.push(PdfTextItem::Text(string));
            self.codes.clear();
        }
    }

    /// Writes what was collected.
    fn flush(&mut self) {
        self.end_string();
        if !self.items.is_empty() {
            self.content.push(PdfOperatorVariant::ShowTextArray {
                elements: mem::take(&mut self.items),
            });
        }
    }
}
