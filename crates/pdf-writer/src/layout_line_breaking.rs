//! Division of paragraphs into lines.

use std::collections::BTreeMap;

use pdf_font_embedding::FontSet;

use crate::{
    error::WriteResult,
    layout_character::LayoutCharacter,
    layout_line::{Line, LineBuilder},
    layout_line_filler::{FilledLine, LineFiller, MeasuredCluster},
    layout_paragraph::Paragraph,
    layout_paragraph_text::ParagraphText,
};

/// Divides paragraphs into lines.
///
/// Lines are broken where Unicode allows it, and within words that are wider than a line.
/// Spaces at the end of a line may reach past its width.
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

    /// Divides `paragraph` into aligned lines. A paragraph with an empty run has one line, and
    /// one without runs has none.
    ///
    /// # Errors
    /// Fails when a font is unknown or cannot be evaluated.
    pub fn break_lines(&self, paragraph: &Paragraph) -> WriteResult<Vec<Line>> {
        if paragraph.runs.is_empty() {
            return Ok(Vec::new());
        }
        let text = paragraph.text();
        let text = ParagraphText::new(&text, &paragraph.runs);
        let builder = LineBuilder {
            text: &text,
            style: &paragraph.style,
            fonts: self.fonts,
        };
        let mut indent = paragraph.style.first_line_indent;
        self.fill(&text, indent)?
            .iter()
            .map(|line| {
                let line = builder.build(&line.span, indent, self.width);
                indent = 0.0;
                line
            })
            .collect()
    }

    /// The width `paragraph` needs to be broken only where its text has line breaks.
    ///
    /// # Errors
    /// Fails when a font is unknown or cannot be evaluated.
    pub(crate) fn natural_width(&self, paragraph: &Paragraph) -> WriteResult<f32> {
        let text = paragraph.text();
        let text = ParagraphText::new(&text, &paragraph.runs);
        let unlimited = LineBreaker::new(self.fonts, f32::INFINITY);
        let mut indent = paragraph.style.first_line_indent;
        let mut widest = 0.0_f32;
        for line in unlimited.fill(&text, indent)? {
            widest = widest.max(line.width + indent);
            indent = 0.0;
        }
        Ok(widest)
    }

    /// Divides `text`, whose first line is indented by `indent`.
    fn fill(&self, text: &ParagraphText<'_>, indent: f32) -> WriteResult<Vec<FilledLine>> {
        let clusters = self.measure(text)?;
        let filler = LineFiller::new(text.text, self.width, indent);
        filler.fill(&clusters, |hyphen| match text.style_at(hyphen) {
            Some(style) => Ok(style.shape_hyphen(self.fonts)?.width()),
            None => Ok(0.0),
        })
    }

    /// The widths of the clusters of `text`, in logical order.
    fn measure(&self, text: &ParagraphText<'_>) -> WriteResult<Vec<MeasuredCluster>> {
        let mut widths: BTreeMap<usize, f32> = BTreeMap::new();
        for piece in text.all_pieces() {
            for glyph in text.shape(&piece, self.fonts)?.glyphs {
                let start = piece.range.start.saturating_add(glyph.cluster.start);
                *widths.entry(start).or_default() += glyph.advance;
            }
        }
        let clusters = widths
            .into_iter()
            .map(|(start, width)| {
                let is_break = text
                    .text
                    .get(start..)
                    .is_some_and(|text| text.starts_with(char::ends_line));
                MeasuredCluster {
                    start,
                    width: if is_break { 0.0 } else { width },
                }
            })
            .collect();
        Ok(clusters)
    }
}
