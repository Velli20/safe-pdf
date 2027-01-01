//! Tables that only show in how their text is aligned.

use pdf_graphics::Bounds;

use crate::{
    column_builder::{DirectedRows, PlacedColumn, RowLevel},
    line_placement::PlacedRow,
    text_table::{TableCell, TextTable},
};

/// The largest distance between the baselines of two rows, in fractions of the font size.
const LARGEST_DISTANCE: f32 = 3.0;
/// The same for lines within a cell.
const LARGEST_LINE_DISTANCE: f32 = 1.35;
/// How much closer lines within a cell are than rows.
const CLOSER_DISTANCE: f32 = 0.87;
/// The narrowest gap between columns, in fractions of the font size.
const NARROWEST_GAP: f32 = 0.5;
/// The width up to which the text of a column is short, in fractions of the font size. That of
/// running text in columns is longer.
const SHORT_TEXT: f32 = 12.0;
/// How far edges that are meant to be the same can be apart, in fractions of the font size.
const EDGE_TOLERANCE: f32 = 0.5;
/// The most levels that are looked at together.
const MOST_LEVELS: usize = 1000;

/// Where a column of a table starts and ends.
#[derive(Debug, Clone, Copy)]
struct ColumnExtent {
    /// The start in the frame.
    left: f32,
    /// The end.
    right: f32,
}

/// The columns that text in several levels leaves gaps between, from left to right.
#[derive(Debug, Clone, Default)]
struct ColumnExtents(Vec<ColumnExtent>);

impl ColumnExtents {
    /// The columns when the text of `level` is added.
    fn with(&self, level: &RowLevel) -> Self {
        let mut extents = self.0.clone();
        extents.extend(level.rows.iter().map(|row| ColumnExtent {
            left: row.extent.left,
            right: row.extent.right,
        }));
        extents.sort_by(|a, b| a.left.total_cmp(&b.left));
        let gap = NARROWEST_GAP * level.size();
        extents.dedup_by(|next, extent| {
            let is_same = next.left - extent.right < gap;
            if is_same {
                extent.right = extent.right.max(next.right);
            }
            is_same
        });
        Self(extents)
    }

    /// The index of the column that `row` is in.
    fn column_of(&self, row: &PlacedRow) -> Option<usize> {
        let middle = f32::midpoint(row.extent.left, row.extent.right);
        let mut extents = self.0.iter();
        extents.position(|extent| (extent.left..=extent.right).contains(&middle))
    }
}

/// Levels below each other whose text forms columns.
struct AlignedLevels<'a> {
    /// The levels.
    levels: &'a [RowLevel],
    /// The columns.
    columns: ColumnExtents,
}

impl<'a> AlignedLevels<'a> {
    /// The first of `levels` with those after it that keep the gaps between its columns.
    fn starting(levels: &'a [RowLevel]) -> Option<Self> {
        let first = levels.first()?;
        let mut columns = ColumnExtents::default().with(first);
        if columns.0.len() < 2 {
            return None;
        }
        let mut count = 1_usize;
        for [level, next] in levels.array_windows().take(MOST_LEVELS) {
            let is_near = next.baseline() - level.baseline() <= LARGEST_DISTANCE * level.size();
            let extended = columns.with(next);
            if !is_near || extended.0.len() < columns.0.len() {
                break;
            }
            columns = extended;
            count = count.saturating_add(1);
        }
        let mut aligned = Self {
            levels: levels.get(..count)?,
            columns,
        };
        aligned.leave_out_text_below();
        Some(aligned)
    }

    /// Leaves out the last levels while they are a single text that does not continue a cell.
    fn leave_out_text_below(&mut self) {
        while let [.., before, last] = self.levels {
            let distance = last.baseline() - before.baseline();
            if last.rows.len() > 1 || distance <= LARGEST_LINE_DISTANCE * last.size() {
                break;
            }
            let count = self.levels.len().saturating_sub(1);
            self.levels = self.levels.get(..count).unwrap_or_default();
        }
    }

    /// Whether this is a table instead of text that is next to each other for another reason.
    fn is_table(&self) -> bool {
        let divided = self.levels.iter().filter(|level| level.rows.len() > 1);
        let divided = divided.count();
        let columns = self.columns.0.len();
        let least = if columns > 2 { 2 } else { 3 };
        if divided < least || divided.saturating_mul(2) < self.levels.len() {
            return false;
        }
        if !self.is_drawn_by_row() {
            return false;
        }
        let rows = (0..columns).map(|column| self.rows_of(column));
        let rows: Vec<_> = rows.collect();
        let long = rows.iter().filter(|rows| !has_short_text(rows)).count();
        long < 2 && rows.iter().all(|rows| is_aligned(rows))
    }

    /// The texts of the column with this index.
    fn rows_of(&self, column: usize) -> Vec<&'a PlacedRow> {
        let rows = self.levels.iter().flat_map(|level| &level.rows);
        rows.filter(|row| self.columns.column_of(row) == Some(column))
            .collect()
    }

    /// Whether most levels are drawn one after the other. Columns of running text and of an index
    /// are drawn one column after the other.
    fn is_drawn_by_row(&self) -> bool {
        let levels = || self.levels.iter().filter(|level| level.rows.len() > 1);
        let lines = |level: &RowLevel| {
            let lines = level.rows.iter().flat_map(|row| row.lines.iter().copied());
            lines.collect::<Vec<_>>()
        };
        let in_order = levels()
            .zip(levels().skip(1))
            .filter(|(level, next)| lines(level).into_iter().max() < lines(next).into_iter().min());
        in_order.count().saturating_mul(2) >= levels().count().saturating_sub(1)
    }

    /// The index of the table row that each level belongs to.
    fn table_rows(&self) -> Vec<usize> {
        let starts_row = |level: &RowLevel| {
            let mut rows = level.rows.iter();
            rows.any(|row| self.columns.column_of(row) == Some(0))
        };
        let windows = self.levels.array_windows();
        let mut distances: Vec<_> = windows
            .filter(|[level, next]| starts_row(level) && starts_row(next))
            .map(|[level, next]| next.baseline() - level.baseline())
            .collect();
        distances.sort_by(f32::total_cmp);
        let usual = distances.get(distances.len() / 2).copied();

        let mut row = 0_usize;
        let mut rows = vec![row];
        for [level, next] in self.levels.array_windows() {
            let distance = next.baseline() - level.baseline();
            let is_close = distance <= LARGEST_LINE_DISTANCE * next.size()
                && usual.is_some_and(|usual| distance < CLOSER_DISTANCE * usual);
            if starts_row(next) || !is_close {
                row = row.saturating_add(1);
            }
            rows.push(row);
        }
        rows
    }
}

/// Whether the text of `rows` is mostly too short for running text.
fn has_short_text(rows: &[&PlacedRow]) -> bool {
    let mut widths: Vec<_> = rows
        .iter()
        .map(|row| row.extent.width() / row.size)
        .collect();
    widths.sort_by(f32::total_cmp);
    let middle = widths.get(widths.len() / 2);
    middle.is_none_or(|middle| *middle <= SHORT_TEXT)
}

/// Whether most of `rows` share their start, their end or their middle.
fn is_aligned(rows: &[&PlacedRow]) -> bool {
    let edges: [fn(&PlacedRow) -> f32; 3] = [
        |row| row.extent.left,
        |row| row.extent.right,
        |row| f32::midpoint(row.extent.left, row.extent.right),
    ];
    let size = rows.iter().map(|row| row.size).fold(0.0, f32::max);
    edges.iter().any(|edge| {
        let mut places: Vec<_> = rows.iter().map(|row| edge(row)).collect();
        places.sort_by(f32::total_cmp);
        let middle = places.get(places.len() / 2).copied().unwrap_or_default();
        let shared = places
            .iter()
            .filter(|place| (*place - middle).abs() <= EDGE_TOLERANCE * size);
        shared.count().saturating_mul(3) >= places.len().saturating_mul(2)
    })
}

impl DirectedRows {
    /// Takes the rows that form tables without lines between the cells.
    pub(crate) fn take_aligned_tables(&mut self) -> Vec<TextTable> {
        self.join_level();
        let mut rest = RowLevel::group(std::mem::take(&mut self.rows));
        let mut tables = Vec::new();
        while !rest.is_empty() {
            let found = AlignedLevels::starting(&rest).filter(AlignedLevels::is_table);
            // A heading over several columns hides the gap between them.
            let hides_gap = found.as_ref().is_some_and(|found| {
                let below = rest.get(1..).and_then(AlignedLevels::starting);
                let below = below.filter(AlignedLevels::is_table);
                below.is_some_and(|below| below.columns.0.len() > found.columns.0.len())
            });
            match found.filter(|_| !hides_gap) {
                Some(found) => {
                    let (rows, columns, count) =
                        (found.table_rows(), found.columns, found.levels.len());
                    let levels = rest.drain(..count).zip(rows);
                    tables.extend(into_table(levels, &columns));
                }
                None => self.rows.extend(rest.remove(0).rows),
            }
        }
        tables
    }
}

/// Puts the text of `levels`, which come with the index of their row, in cells.
fn into_table(
    levels: impl Iterator<Item = (RowLevel, usize)>,
    columns: &ColumnExtents,
) -> Option<TextTable> {
    let mut texts: Vec<CellText> = Vec::new();
    for (level, row) in levels {
        for text in level.rows {
            let column = columns.column_of(&text)?;
            let same = texts
                .iter_mut()
                .rev()
                .take_while(|cell| cell.row == row)
                .find(|cell| cell.column == column);
            match same {
                Some(cell) => cell.rows.push(text),
                None => texts.push(CellText {
                    row,
                    column,
                    rows: vec![text],
                }),
            }
        }
    }
    texts.sort_by_key(|cell| (cell.row, cell.column));
    let bounds = texts.iter().filter_map(|cell| cell.rows.bounds());
    Some(TextTable {
        bounds: bounds.reduce(|all, cell| all.union(&cell))?,
        rows: texts.last()?.row.saturating_add(1),
        columns: columns.0.len(),
        is_ruled: false,
        cells: texts
            .into_iter()
            .map(|cell| TableCell {
                row: cell.row,
                column: cell.column,
                row_span: 1,
                column_span: 1,
                paragraphs: PlacedColumn::paragraphs_of(cell.rows),
            })
            .collect(),
    })
}

/// The text of a cell.
struct CellText {
    /// The index of its row.
    row: usize,
    /// The index of its column.
    column: usize,
    /// The text.
    rows: Vec<PlacedRow>,
}
