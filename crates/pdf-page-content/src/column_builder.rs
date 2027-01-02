//! Division of the text of a page into columns.

use pdf_graphics::LineFrame;

use crate::{
    line_placement::PlacedRow,
    page_content::PageContent,
    text_paragraph::{TextColumn, TextParagraph},
};

/// The widest gap between a list marker and its text, in fractions of the font size.
const WIDEST_MARKER_GAP: f32 = 5.0;
/// The widest gap between other parts of a row, in fractions of the font size. Those of a line are
/// already together unless they are drawn out of order or with unusual spacing.
const WIDEST_PART_GAP: f32 = 0.6;
/// The largest distance between the baselines of a column, in fractions of the font size.
const LARGEST_DISTANCE: f32 = 3.0;
/// How much of rows below each other has to overlap, in fractions of the font size.
const LEAST_OVERLAP: f32 = 0.5;

/// The text of a page that runs in one direction.
pub(crate) struct DirectedRows {
    /// The coordinate system the rows are placed in.
    pub(crate) frame: LineFrame,
    /// The rows, one for each line.
    pub(crate) rows: Vec<PlacedRow>,
}

/// Rows on the same baseline.
pub(crate) struct RowLevel {
    /// The rows from left to right. There is at least one.
    pub(crate) rows: Vec<PlacedRow>,
}

impl RowLevel {
    /// Groups `rows` by their baselines, from the first to the last.
    pub(crate) fn group(mut rows: Vec<PlacedRow>) -> Vec<Self> {
        rows.sort_by(|a, b| a.baseline.total_cmp(&b.baseline));
        let mut rest = rows.into_iter().peekable();
        let mut levels = Vec::new();
        while let Some(first) = rest.next() {
            let mut rows = vec![first];
            while let Some(row) =
                rest.next_if(|row| rows.iter().all(|other| other.is_level_with(row)))
            {
                rows.push(row);
            }
            rows.sort_by(|a, b| a.extent.left.total_cmp(&b.extent.left));
            levels.push(Self { rows });
        }
        levels
    }

    /// How far across the rows the baseline is.
    pub(crate) fn baseline(&self) -> f32 {
        self.rows.first().map_or(0.0, |row| row.baseline)
    }

    /// The largest font size.
    pub(crate) fn size(&self) -> f32 {
        self.rows.iter().map(|row| row.size).fold(0.0, f32::max)
    }
}

impl DirectedRows {
    /// Groups the visible lines of `content` by their direction.
    pub(crate) fn read(content: &PageContent) -> Vec<Self> {
        let mut groups: Vec<Self> = Vec::new();
        for (index, line) in content.lines.iter().enumerate() {
            let Some(longest) = line.longest_text(content) else {
                continue;
            };
            let Some(frame) = longest.text_frame() else {
                continue;
            };
            let same = groups
                .iter_mut()
                .find(|group| group.frame.is_parallel_to(&frame));
            // Positions are only comparable when they are measured in the same frame.
            let frame = same.as_ref().map_or(frame, |group| group.frame);
            let Some(row) = PlacedRow::of_line(content, index, longest, &frame) else {
                continue;
            };
            match same {
                Some(group) => group.rows.push(row),
                None => groups.push(Self {
                    frame,
                    rows: vec![row],
                }),
            }
        }
        groups
    }

    /// Joins the rows on the same baseline that continue each other, and sorts the rows.
    pub(crate) fn join_level(&mut self) {
        for level in RowLevel::group(std::mem::take(&mut self.rows)) {
            let mut joined: Vec<PlacedRow> = Vec::new();
            for row in level.rows {
                let before = joined.pop_if(|before| before.is_continued_by(&row));
                joined.push(match before {
                    Some(before) => before.join(row),
                    None => row,
                });
            }
            self.rows.append(&mut joined);
        }
        self.rows.sort_by(|a, b| a.baseline.total_cmp(&b.baseline));
    }

    /// The columns of `groups` in the order their text is drawn in, with their paragraphs.
    pub(crate) fn into_text_columns(groups: Vec<Self>) -> Vec<TextColumn> {
        let groups = groups.into_iter();
        let mut columns: Vec<_> = groups.flat_map(Self::into_columns).collect();
        columns.sort_by_key(PlacedColumn::first_line);
        columns
            .into_iter()
            .filter_map(PlacedColumn::into_text_column)
            .collect()
    }

    /// Divides the rows into columns.
    pub(crate) fn into_columns(mut self) -> Vec<PlacedColumn> {
        self.join_level();
        let previous = self.previous_rows();
        let mut columns: Vec<PlacedColumn> = Vec::new();
        let mut column_of_row: Vec<usize> = Vec::new();
        for (row, previous) in self.rows.into_iter().zip(previous) {
            let column = previous.and_then(|previous| column_of_row.get(previous).copied());
            let column = column.unwrap_or(columns.len());
            match columns.get_mut(column) {
                Some(column) => column.rows.push(row),
                None => columns.push(PlacedColumn { rows: vec![row] }),
            }
            column_of_row.push(column);
        }
        columns
    }

    /// For each row, the one whose column it continues: they are the nearest to each other.
    fn previous_rows(&self) -> Vec<Option<usize>> {
        let rows = || self.rows.iter().enumerate();
        let below: Vec<_> = rows()
            .map(|(index, row)| row.nearest(rows().skip(index.saturating_add(1))))
            .collect();
        rows()
            .map(|(index, row)| {
                let above = row.nearest(rows().take(index).rev())?;
                (below.get(above).copied().flatten() == Some(index)).then_some(above)
            })
            .collect()
    }
}

impl PlacedRow {
    /// Whether `next`, which is on the same baseline and starts after this row, belongs to it. It
    /// can cover this row, as text that is drawn twice to look bold.
    fn is_continued_by(&self, next: &Self) -> bool {
        let widest = if self.is_only_marker {
            WIDEST_MARKER_GAP
        } else {
            WIDEST_PART_GAP
        };
        next.extent.left - self.extent.right <= widest * next.size
    }

    /// The index of the nearest of `rows`, which come with growing distance, that can be in the
    /// same column. `None` when several are equally near, as two columns below a heading.
    fn nearest<'a>(&self, rows: impl Iterator<Item = (usize, &'a Self)>) -> Option<usize> {
        let mut nearest: Option<(usize, &Self)> = None;
        for (index, row) in rows {
            if (row.baseline - self.baseline).abs() > LARGEST_DISTANCE * self.size {
                break;
            }
            if let Some((_, nearest)) = nearest
                && !nearest.is_level_with(row)
            {
                break;
            }
            if row.is_level_with(self) || !self.is_aligned_with(row) {
                continue;
            }
            if nearest.is_some() {
                return None;
            }
            nearest = Some((index, row));
        }
        nearest.map(|(index, _)| index)
    }

    /// Whether enough of `other` is above or below this row.
    fn is_aligned_with(&self, other: &Self) -> bool {
        let (extent, other_extent) = (&self.extent, &other.extent);
        let shortest = extent.width().min(other_extent.width());
        let least = (LEAST_OVERLAP * self.size.min(other.size)).min(shortest / 2.0);
        let overlap = extent.right.min(other_extent.right) - extent.left.max(other_extent.left);
        overlap > least
    }
}

/// Rows below each other.
pub(crate) struct PlacedColumn {
    /// The rows, from the first to the last.
    pub(crate) rows: Vec<PlacedRow>,
}

impl PlacedColumn {
    /// The paragraphs that `rows` form when they are all in one column, as in a cell.
    pub(crate) fn paragraphs_of(rows: Vec<PlacedRow>) -> Vec<TextParagraph> {
        let levels = RowLevel::group(rows).into_iter();
        let rows = levels.filter_map(|level| level.rows.into_iter().reduce(PlacedRow::join));
        let column = Self {
            rows: rows.collect(),
        };
        column
            .into_text_column()
            .map_or_else(Vec::new, |column| column.paragraphs)
    }

    /// The index of the line that is drawn first.
    pub(crate) fn first_line(&self) -> Option<usize> {
        self.rows.iter().flat_map(|row| &row.lines).min().copied()
    }
}
