//! Division of paragraphs into lines.

use std::{collections::BTreeMap, ops::Range};

use unicode_linebreak::{BreakOpportunity, linebreaks};

use crate::{
    error::WriteResult,
    font::FontSet,
    layout_character::{LayoutCharacter, SOFT_HYPHEN},
    layout_line::{Line, LineBuilder, LineSpan},
    layout_paragraph::Paragraph,
    layout_paragraph_text::ParagraphText,
};

/// How far a line may exceed its width, in points, since rounding makes the sum of advances
/// inexact.
pub(crate) const TOLERANCE: f32 = 0.01;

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
        let mut filler = LineFiller {
            text,
            width: self.width,
            indent,
            lines: Vec::new(),
            start: 0,
            line_width: 0.0,
            hanging_width: 0.0,
        };
        let clusters = self.measure(text)?;
        let mut rest = clusters.as_slice();
        let mut start = 0;
        for (end, opportunity) in linebreaks(text.text) {
            let count = rest.partition_point(|cluster| cluster.start < end);
            let (clusters, others) = rest.split_at_checked(count).unwrap_or((rest, &[]));
            rest = others;
            filler.add(&self.unit(text, start..end, clusters)?);
            if opportunity == BreakOpportunity::Mandatory {
                filler.end_line(end, true);
            }
            start = end;
        }
        // Text that ends with a line break has an empty line after it.
        if filler.lines.is_empty() || text.text.ends_with(char::ends_line) {
            filler.end_line(text.text.len(), true);
        }
        Ok(filler.lines)
    }

    /// Measures the text in `range`, which is not broken unless it has to be.
    fn unit<'c>(
        &self,
        text: &ParagraphText<'_>,
        range: Range<usize>,
        clusters: &'c [MeasuredCluster],
    ) -> WriteResult<UnbreakableUnit<'c>> {
        let content = text.slice(&range);
        let visible = content
            .trim_end_matches(|character: char| character.hangs() || character.ends_line())
            .len();
        let visible_end = range.start.saturating_add(visible);
        let mut visible_width: f32 = clusters
            .iter()
            .filter(|cluster| cluster.start < visible_end)
            .map(|cluster| cluster.width)
            .sum();
        if content.ends_with(SOFT_HYPHEN)
            && let Some(style) = text.style_at(visible_end)
        {
            visible_width += style.shape_hyphen(self.fonts)?.width();
        }
        Ok(UnbreakableUnit {
            start: range.start,
            clusters,
            visible_width,
            hanging_width: clusters
                .iter()
                .filter(|cluster| cluster.start >= visible_end)
                .map(|cluster| cluster.width)
                .sum(),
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

/// The width of characters that are drawn together.
struct MeasuredCluster {
    /// The position of the first character.
    start: usize,
    /// The width.
    width: f32,
}

/// Text between two places a line can be broken at.
struct UnbreakableUnit<'a> {
    /// The position of the first character.
    start: usize,
    /// What it consists of.
    clusters: &'a [MeasuredCluster],
    /// The width when the line ends after it, with a hyphen if that shows one.
    visible_width: f32,
    /// The width of the spaces at its end.
    hanging_width: f32,
}

/// A line with its approximate width.
struct FilledLine {
    /// The text.
    span: LineSpan,
    /// The width without spaces at the end.
    width: f32,
}

/// Puts as much text as fits on each line.
struct LineFiller<'a> {
    /// The paragraph.
    text: &'a ParagraphText<'a>,
    /// The width available to lines.
    width: f32,
    /// How much less is available to the first line.
    indent: f32,
    /// The finished lines.
    lines: Vec<FilledLine>,
    /// Where the current line starts.
    start: usize,
    /// The width of the current line, with the spaces at its end.
    line_width: f32,
    /// The width of the spaces at the end of the current line.
    hanging_width: f32,
}

impl LineFiller<'_> {
    /// Whether the current line can be `width` wide.
    fn fits(&self, width: f32) -> bool {
        let indent = if self.lines.is_empty() {
            self.indent
        } else {
            0.0
        };
        width <= self.width - indent + TOLERANCE
    }

    /// Adds `unit` to the current line, or the next one when it does not fit.
    fn add(&mut self, unit: &UnbreakableUnit<'_>) {
        if unit.start > self.start && !self.fits(self.line_width + unit.visible_width) {
            self.end_line(unit.start, false);
        }
        if self.fits(self.line_width + unit.visible_width) {
            self.line_width += unit.clusters.iter().map(|it| it.width).sum::<f32>();
        } else {
            self.add_divided(unit);
        }
        self.hanging_width = unit.hanging_width;
    }

    /// Adds `unit`, which is wider than a line, cluster by cluster. Each line gets at least
    /// one.
    fn add_divided(&mut self, unit: &UnbreakableUnit<'_>) {
        let visible_width: f32 =
            unit.clusters.iter().map(|it| it.width).sum::<f32>() - unit.hanging_width;
        let mut added = 0.0;
        for cluster in unit.clusters {
            // Spaces at the end stay on the line.
            let is_visible = added + TOLERANCE < visible_width;
            if is_visible
                && cluster.start > self.start
                && !self.fits(self.line_width + cluster.width)
            {
                self.end_line(cluster.start, false);
            }
            self.line_width += cluster.width;
            added += cluster.width;
        }
    }

    /// Ends the current line before `end`.
    fn end_line(&mut self, end: usize, is_last: bool) {
        let drawn = self
            .text
            .slice(&(self.start..end))
            .trim_end_matches(char::ends_line);
        let word = drawn.strip_suffix(SOFT_HYPHEN).filter(|_| !is_last);
        let length = word.unwrap_or(drawn).len();
        self.lines.push(FilledLine {
            span: LineSpan {
                range: self.start..self.start.saturating_add(length),
                is_hyphenated: word.is_some(),
                is_last,
            },
            width: self.line_width - self.hanging_width,
        });
        self.start = end;
        self.line_width = 0.0;
        self.hanging_width = 0.0;
    }
}
