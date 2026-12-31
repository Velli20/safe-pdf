//! Division of columns into paragraphs, and how those are set.

use pdf_graphics::{Bounds, TextAlignment};

use crate::{
    column_builder::PlacedColumn,
    line_placement::PlacedRow,
    list_marker::ListMarkerKind,
    text_paragraph::{TextColumn, TextParagraph},
};

/// How far edges that are meant to be the same can be apart, in fractions of the font size.
const EDGE_TOLERANCE: f32 = 0.3;
/// How far the ends of justified rows can be apart, in fractions of the font size. They are exact
/// up to rounding, while those of other rows are often close by chance.
const JUSTIFIED_TOLERANCE: f32 = 0.03;
/// The largest indent of a first line, in fractions of the font size. Rows with a common end that
/// start farther apart are set against that end.
const LARGEST_INDENT: f32 = 4.0;
/// How much larger the distance to the next paragraph is than that between rows around it.
const PARAGRAPH_DISTANCE: f32 = 1.2;
/// The largest usual distance of two baselines in a paragraph, in fractions of the font size.
/// Larger ones need others like them.
const LARGEST_SPACING: f32 = 1.8;
/// The space that is left on a row although the next word fits, in fractions of the font size:
/// that between the words and some more, as words are not always moved up.
const LEFT_SPACE: f32 = 0.75;

impl PlacedColumn {
    /// The column with its paragraphs.
    pub(crate) fn into_text_column(self) -> Option<TextColumn> {
        let bounds = self.rows.bounds()?;
        let mut paragraphs = Vec::new();
        for rows in self.evenly_spaced() {
            let rows = DirectedBlock::new(rows);
            let block = RowBlock(&rows.rows).paragraphs().into_iter();
            paragraphs.extend(block.filter_map(|block| block.describe(rows.is_right_to_left)));
        }
        Some(TextColumn { bounds, paragraphs })
    }

    /// Divides the rows where the distance grows or the size of the text changes.
    fn evenly_spaced(self) -> Vec<Vec<PlacedRow>> {
        // Rows with text of different sizes have no distance to compare.
        let distances: Vec<_> = self
            .rows
            .array_windows()
            .map(|[row, next]| {
                let distance = next.baseline - row.baseline;
                row.is_as_large_as(next).then_some(distance)
            })
            .collect();

        let mut blocks = Vec::new();
        let mut block = Vec::new();
        for (index, row) in self.rows.into_iter().enumerate() {
            let distance = distances.get(index).copied().flatten();
            let usual = LARGEST_SPACING * row.size;
            // Comparing usual distances with farther ones would let two tight rows divide all
            // those near them. Wide ones are often between paragraphs of a single row.
            let reach = if distance.is_some_and(|distance| distance > usual) {
                2
            } else {
                1
            };
            let nearby = index.saturating_sub(reach)..=index.saturating_add(reach);
            let around = nearby
                .filter(|other| *other != index)
                .filter_map(|other| distances.get(other).copied().flatten())
                .reduce(f32::min);
            let largest = around.map_or(usual, |around| PARAGRAPH_DISTANCE * around);
            block.push(row);
            if distance.is_none_or(|distance| distance > largest) {
                blocks.push(std::mem::take(&mut block));
            }
        }
        blocks
    }
}

/// Rows placed in the direction their text is read in.
struct DirectedBlock {
    /// The rows.
    rows: Vec<PlacedRow>,
    /// Whether that is from right to left.
    is_right_to_left: bool,
}

impl DirectedBlock {
    /// Finds the direction of `rows`. They have the same, since a single row can hold only digits
    /// or a foreign name.
    fn new(mut rows: Vec<PlacedRow>) -> Self {
        let counts = rows.iter().map(|row| row.right_to_left);
        let is_right_to_left = counts.fold(0, i32::saturating_add) > 0;
        if is_right_to_left {
            rows = rows.into_iter().map(PlacedRow::mirrored).collect();
        }
        Self {
            rows,
            is_right_to_left,
        }
    }
}

impl TextParagraph {
    /// Describes `rows`, whose lines come from left to right, as one paragraph.
    pub(crate) fn of_rows(rows: Vec<PlacedRow>) -> Option<Self> {
        let rows = DirectedBlock::new(rows);
        RowBlock(&rows.rows).describe(rows.is_right_to_left)
    }
}

/// Rows with text of one size and even distances, placed in the direction their text is read in.
#[derive(Clone, Copy)]
struct RowBlock<'a>(&'a [PlacedRow]);

impl<'a> RowBlock<'a> {
    /// Divides the block into paragraphs.
    fn paragraphs(self) -> Vec<Self> {
        let is_even = matches!(
            self.alignment(),
            Some(TextAlignment::Center | TextAlignment::End)
        );
        let end = self.common_end();
        let mut paragraphs = Vec::new();
        let mut start = 0_usize;
        for index in 1..self.0.len() {
            let (Some(rows), Some(row)) = (self.0.get(start..index), self.0.get(index)) else {
                break;
            };
            let paragraph = Self(rows);
            let continues = if is_even {
                !row.has_bullet()
            } else {
                paragraph.continues_with(row, end)
            };
            if !continues {
                paragraphs.push(paragraph);
                start = index;
            }
        }
        if let Some(rows) = self.0.get(start..) {
            paragraphs.push(Self(rows));
        }
        paragraphs
    }

    /// Whether `row`, the one after this paragraph, belongs to it, in text that ends at `end`.
    fn continues_with(&self, row: &PlacedRow, end: f32) -> bool {
        let (Some(first), Some(last)) = (self.0.first(), self.0.last()) else {
            return true;
        };
        // The first word would have been on the row before, unless a new paragraph began.
        if end - last.extent.right > row.first_word + LEFT_SPACE * row.size {
            return false;
        }
        let shift = row.extent.left - last.extent.left;
        let is_same_edge = shift.abs() <= EDGE_TOLERANCE * row.size;
        if self.is_before_item(row, is_same_edge) {
            return false;
        }
        if is_same_edge {
            return true;
        }
        // Only the first row can start elsewhere. That of a list item is never farther in.
        self.0.len() == 1 && (shift > 0.0 || first.marker.is_none())
    }

    /// Whether `row`, the one after this paragraph, starts a list item. `is_same_edge` tells
    /// whether it starts where the row before it does.
    fn is_before_item(&self, row: &PlacedRow, is_same_edge: bool) -> bool {
        let Some(marker) = &row.marker else {
            return false;
        };
        if row.has_bullet() || !is_same_edge {
            return true;
        }
        let item = self.0.first().and_then(|first| first.marker.as_ref());
        item.is_some_and(|item| item.kind == marker.kind)
    }

    /// Where full rows end: the farthest end that two rows share, or else that of any.
    fn common_end(&self) -> f32 {
        let mut rows: Vec<_> = self.0.iter().collect();
        rows.sort_by(|a, b| b.extent.right.total_cmp(&a.extent.right));
        let shared = rows
            .array_windows()
            .find(|[row, next]| row.extent.right - next.extent.right <= EDGE_TOLERANCE * row.size);
        let farthest = shared.map(|[row, _]| row).or_else(|| rows.first());
        farthest.map_or(f32::INFINITY, |row| row.extent.right)
    }

    /// The largest font size.
    fn size(&self) -> f32 {
        self.0.iter().map(|row| row.size).fold(0.0, f32::max)
    }

    /// How far apart the places of `edge` are.
    fn spread(&self, edge: impl Fn(&PlacedRow) -> f32) -> f32 {
        let places = || self.0.iter().map(&edge);
        let farthest = places().fold(f32::NEG_INFINITY, f32::max);
        farthest - places().fold(f32::INFINITY, f32::min)
    }

    /// Whether most rows start at the same place, that of the farthest out.
    fn has_common_start(&self) -> bool {
        let starts = || self.0.iter().map(|row| row.extent.left);
        let farthest = starts().fold(f32::INFINITY, f32::min);
        let tolerance = EDGE_TOLERANCE * self.size();
        let shared = starts().filter(|start| start - farthest <= tolerance);
        shared.count().saturating_mul(2) >= self.0.len()
    }

    /// How the rows fill the width; `None` when they do not tell.
    fn alignment(&self) -> Option<TextAlignment> {
        let (_, after_first) = self.0.split_first()?;
        let (_, before_last) = self.0.split_last()?;
        if after_first.is_empty() {
            return None;
        }
        let tolerance = EDGE_TOLERANCE * self.size();
        let start = |row: &PlacedRow| row.extent.left;
        let end = |row: &PlacedRow| row.extent.right;
        let indent = self.spread(start);
        if indent > tolerance {
            let shares_end = self.spread(end) <= tolerance;
            // Rows with a common end can also merely differ by the indent of the first.
            if shares_end && (indent > LARGEST_INDENT * self.size() || !self.has_common_start()) {
                return Some(TextAlignment::End);
            }
            let center = |row: &PlacedRow| f32::midpoint(start(row), end(row));
            if !shares_end && self.spread(center) <= tolerance {
                return Some(TextAlignment::Center);
            }
        }
        let others = Self(after_first);
        if others.spread(start) > EDGE_TOLERANCE * others.size() {
            return None;
        }
        // A single full row does not tell whether others would end at the same place.
        let full = if before_last.len() > 1 {
            Self(before_last)
        } else {
            *self
        };
        if full.spread(end) <= JUSTIFIED_TOLERANCE * self.size() {
            return Some(TextAlignment::Justify);
        }
        Some(TextAlignment::Start)
    }

    /// The usual distance between baselines.
    fn line_spacing(&self) -> Option<f32> {
        let following = self.0.array_windows();
        let mut distances: Vec<_> = following
            .map(|[row, next]| next.baseline - row.baseline)
            .collect();
        distances.sort_by(f32::total_cmp);
        distances.get(distances.len() / 2).copied()
    }

    /// How much farther in the first row starts than the others.
    fn first_line_indent(&self) -> f32 {
        let Some((first, others)) = self.0.split_first() else {
            return 0.0;
        };
        let start = others.iter().map(|row| row.extent.left);
        start
            .reduce(f32::min)
            .map_or(0.0, |start| first.extent.left - start)
    }

    /// Describes the rows as one paragraph, whose text is read in the direction given.
    fn describe(self, is_right_to_left: bool) -> Option<TextParagraph> {
        let alignment = self.alignment();
        let has_start = matches!(
            alignment,
            Some(TextAlignment::Start | TextAlignment::Justify)
        );
        Some(TextParagraph {
            rows: self.0.iter().map(|row| row.lines.clone()).collect(),
            bounds: self.0.bounds()?,
            is_right_to_left,
            alignment,
            line_spacing: self.line_spacing(),
            first_line_indent: if has_start {
                self.first_line_indent()
            } else {
                0.0
            },
            marker: self.0.first()?.marker.clone(),
        })
    }
}

impl PlacedRow {
    /// Whether it starts with a bullet.
    fn has_bullet(&self) -> bool {
        let marker = self.marker.as_ref();
        marker.is_some_and(|marker| marker.kind == ListMarkerKind::Bullet)
    }
}
