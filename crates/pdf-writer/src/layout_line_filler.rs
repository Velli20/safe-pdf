//! Division of measured text into lines.

use std::ops::Range;

use unicode_linebreak::{BreakOpportunity, linebreaks};

use crate::{
    error::WriteResult,
    layout_area::TOLERANCE,
    layout_character::{LayoutCharacter, SOFT_HYPHEN},
    layout_line::LineSpan,
};

/// The width of characters that are drawn together.
pub(crate) struct MeasuredCluster {
    /// The position of the first character.
    pub(crate) start: usize,
    /// The width.
    pub(crate) width: f32,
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
    /// The position of the soft hyphen it ends with.
    hyphen: Option<usize>,
}

impl<'a> UnbreakableUnit<'a> {
    /// Measures the part `range` of `text`, which consists of `clusters`, without the hyphen it
    /// may end with.
    fn new(text: &str, range: Range<usize>, clusters: &'a [MeasuredCluster]) -> Self {
        let content = text.get(range.clone()).unwrap_or_default();
        let visible = content
            .trim_end_matches(|character: char| character.hangs() || character.ends_line())
            .len();
        let visible_end = range.start.saturating_add(visible);
        let is_visible = |cluster: &&MeasuredCluster| cluster.start < visible_end;
        let width = |cluster: &MeasuredCluster| cluster.width;
        Self {
            start: range.start,
            clusters,
            visible_width: clusters.iter().filter(is_visible).map(width).sum(),
            hanging_width: clusters
                .iter()
                .filter(|cluster| !is_visible(cluster))
                .map(width)
                .sum(),
            hyphen: content.ends_with(SOFT_HYPHEN).then_some(visible_end),
        }
    }
}

/// A line with its approximate width.
pub(crate) struct FilledLine {
    /// The text.
    pub(crate) span: LineSpan,
    /// The width without spaces at the end.
    pub(crate) width: f32,
}

/// Puts as much text as fits on each line.
pub(crate) struct LineFiller<'a> {
    /// The text.
    text: &'a str,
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

impl<'a> LineFiller<'a> {
    /// Starts to divide `text` into lines of `width`, the first of which is indented by `indent`.
    pub(crate) fn new(text: &'a str, width: f32, indent: f32) -> Self {
        Self {
            text,
            width,
            indent,
            lines: Vec::new(),
            start: 0,
            line_width: 0.0,
            hanging_width: 0.0,
        }
    }

    /// Divides the text, which consists of `clusters`. `hyphen_width` returns the width of the
    /// hyphen that a line ends with at the soft hyphen at a position.
    ///
    /// # Errors
    /// Fails when `hyphen_width` does.
    pub(crate) fn fill(
        mut self,
        clusters: &[MeasuredCluster],
        mut hyphen_width: impl FnMut(usize) -> WriteResult<f32>,
    ) -> WriteResult<Vec<FilledLine>> {
        let mut rest = clusters;
        let mut start = 0;
        for (end, opportunity) in linebreaks(self.text) {
            let count = rest.partition_point(|cluster| cluster.start < end);
            let (clusters, others) = rest.split_at_checked(count).unwrap_or((rest, &[]));
            rest = others;
            let mut unit = UnbreakableUnit::new(self.text, start..end, clusters);
            if let Some(hyphen) = unit.hyphen {
                unit.visible_width += hyphen_width(hyphen)?;
            }
            self.add(&unit);
            if opportunity == BreakOpportunity::Mandatory {
                self.end_line(end, true);
            }
            start = end;
        }
        // Text that ends with a line break has an empty line after it.
        if self.lines.is_empty() || self.text.ends_with(char::ends_line) {
            self.end_line(self.text.len(), true);
        }
        Ok(self.lines)
    }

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
            .get(self.start..end)
            .unwrap_or_default()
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
