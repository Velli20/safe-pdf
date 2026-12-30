//! Division of the text of a page into columns.

use crate::{
    line_placement::{PlacedRow, ReadingFrame},
    page_content::PageContent,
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
    frame: ReadingFrame,
    /// The rows, one for each line.
    rows: Vec<PlacedRow>,
}

impl DirectedRows {
    /// Groups the visible ones of `lines`, the indices of lines of `content`, by their direction.
    pub(crate) fn read(content: &PageContent, lines: impl Iterator<Item = usize>) -> Vec<Self> {
        let mut groups: Vec<Self> = Vec::new();
        for index in lines {
            let line = content.lines.get(index);
            let Some(frame) = line.and_then(|line| ReadingFrame::of(content, line)) else {
                continue;
            };
            let same = groups
                .iter_mut()
                .find(|group| group.frame.is_parallel(&frame));
            // Positions are only comparable when they are measured in the same frame.
            let frame = same.as_ref().map_or(frame, |group| group.frame);
            let Some(row) = PlacedRow::of_line(content, index, &frame) else {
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

    /// Joins the rows on the same baseline for which `belongs` accepts a row and the one after
    /// it, and sorts the rows.
    fn join_level(&mut self, belongs: impl Fn(&PlacedRow, &PlacedRow) -> bool) {
        self.rows.sort_by(|a, b| a.baseline.total_cmp(&b.baseline));
        let mut rest = std::mem::take(&mut self.rows).into_iter().peekable();
        while let Some(first) = rest.next() {
            let mut level = vec![first];
            while let Some(row) =
                rest.next_if(|row| level.iter().all(|other| other.is_level_with(row)))
            {
                level.push(row);
            }
            level.sort_by(|a, b| a.extent.left.total_cmp(&b.extent.left));
            let mut joined: Vec<PlacedRow> = Vec::new();
            for row in level {
                let before = joined.pop_if(|before| belongs(before, &row));
                joined.push(match before {
                    Some(before) => before.join(row),
                    None => row,
                });
            }
            self.rows.append(&mut joined);
        }
        self.rows.sort_by(|a, b| a.baseline.total_cmp(&b.baseline));
    }

    /// Divides the rows into columns.
    pub(crate) fn into_columns(mut self) -> Vec<PlacedColumn> {
        self.join_level(PlacedRow::is_continued_by);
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
    /// Places the lines with the indices `lines`, whatever is between them.
    pub(crate) fn of_lines(content: &PageContent, lines: &[usize]) -> Option<Self> {
        let mut lines = lines.to_vec();
        lines.sort_unstable();
        lines.dedup();
        let mut placed = DirectedRows::read(content, lines.iter().copied()).pop()?;
        // Others do not exist, show nothing or run in another direction.
        if placed.rows.len() != lines.len() {
            return None;
        }
        placed.join_level(|_, _| true);
        Some(Self { rows: placed.rows })
    }

    /// The index of the line that is drawn first.
    pub(crate) fn first_line(&self) -> Option<usize> {
        self.rows.iter().flat_map(|row| &row.lines).min().copied()
    }
}
