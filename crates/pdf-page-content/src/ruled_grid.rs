//! Cells between the lines of a table.

use pdf_graphics::{Bounds, point::Point, rect::Rect};

use crate::ruling_lines::{RulingLine, RulingLines};

/// How far lines that meet can be apart, in points.
const LARGEST_GAP: f32 = 2.0;
/// How far apart lines are that stand for one border, as double ones, in points.
const BORDER_WIDTH: f32 = 4.0;
/// How far lines reach beyond the outermost border across them when that side is open, in points.
const LEAST_OPEN_SIDE: f32 = 10.0;
/// The most lines of a page that are looked at. Drawings have more.
const MOST_LINES: usize = 3000;
/// The most cells of a table.
const MOST_CELLS: usize = 10_000;

/// The cells that lines around them form.
#[derive(Debug, Clone)]
pub(crate) struct RuledGrid {
    /// How many rows there are.
    pub(crate) rows: usize,
    /// How many columns there are.
    pub(crate) columns: usize,
    /// The cells by row and column.
    pub(crate) cells: Vec<GridCell>,
    /// The extent in the frame of the text.
    pub(crate) bounds: Rect,
}

/// A cell, which can take the place of several ones.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct GridCell {
    /// The index of its first row.
    pub(crate) row: usize,
    /// The index of its first column.
    pub(crate) column: usize,
    /// How many rows it takes.
    pub(crate) row_span: usize,
    /// How many columns it takes.
    pub(crate) column_span: usize,
    /// The extent in the frame of the text.
    pub(crate) area: Rect,
}

impl RuledGrid {
    /// Finds the grids that `lines` form, the smallest first, since they can be within others.
    pub(crate) fn find(lines: &RulingLines) -> Vec<Self> {
        if lines.len() > MOST_LINES {
            return Vec::new();
        }
        let connected = lines.connected().into_iter();
        let mut grids: Vec<_> = connected
            .filter_map(|lines| GridBorders::new(lines)?.into_grid())
            .collect();
        let area = |grid: &Self| grid.bounds.width() * grid.bounds.height();
        grids.sort_by(|a, b| area(a).total_cmp(&area(b)));
        grids
    }

    /// The index of the cell at `place` in the frame.
    pub(crate) fn cell_at(&self, place: Point) -> Option<usize> {
        if !self.bounds.contains(place) {
            return None;
        }
        self.cells.iter().position(|cell| cell.area.contains(place))
    }
}

impl RulingLines {
    /// Divides the lines into those that are connected with each other.
    fn connected(&self) -> Vec<Self> {
        let mut groups: Vec<Self> = Vec::new();
        for along in &self.along {
            groups.push(Self {
                along: vec![*along],
                across: Vec::new(),
            });
        }
        for across in &self.across {
            let meets = |group: &mut Self| {
                let mut along = group.along.iter();
                along.any(|along| {
                    along.reaches(across.place, LARGEST_GAP)
                        && across.reaches(along.place, LARGEST_GAP)
                })
            };
            let mut joined = Self {
                along: Vec::new(),
                across: vec![*across],
            };
            for group in groups.extract_if(.., meets) {
                joined.along.extend(group.along);
                joined.across.extend(group.across);
            }
            if !joined.along.is_empty() {
                groups.push(joined);
            }
        }
        groups
    }
}

/// Connected lines, and the borders they stand for.
struct GridBorders {
    /// The lines.
    lines: RulingLines,
    /// The places of the borders between columns, and of the outer ones.
    columns: Vec<f32>,
    /// The places of those between rows.
    rows: Vec<f32>,
    /// The extent of the lines.
    bounds: Rect,
}

impl GridBorders {
    /// Finds the borders; `None` when they are around less than two cells, or too many.
    fn new(lines: RulingLines) -> Option<Self> {
        let bounds = lines.bounds()?;
        let columns = borders(&lines.across, bounds.left, bounds.right);
        let rows = borders(&lines.along, bounds.top, bounds.bottom);
        let cells = columns
            .len()
            .checked_sub(1)?
            .checked_mul(rows.len().checked_sub(1)?)?;
        (2..=MOST_CELLS).contains(&cells).then_some(Self {
            lines,
            columns,
            rows,
            bounds,
        })
    }

    /// The edges of the row with this `index`.
    fn row(&self, index: usize) -> Option<[f32; 2]> {
        Some([
            *self.rows.get(index)?,
            *self.rows.get(index.checked_add(1)?)?,
        ])
    }

    /// The edges of the column with this `index`.
    fn column(&self, index: usize) -> Option<[f32; 2]> {
        let next = index.checked_add(1)?;
        Some([*self.columns.get(index)?, *self.columns.get(next)?])
    }

    /// Whether the cell at `row` and `column` continues in the next column.
    fn is_open_to_next_column(&self, row: usize, column: usize) -> bool {
        let (Some([top, bottom]), Some([_, border])) = (self.row(row), self.column(column)) else {
            return false;
        };
        let is_last = column.saturating_add(2) >= self.columns.len();
        !is_last && !is_drawn(&self.lines.across, border, f32::midpoint(top, bottom))
    }

    /// Whether the cell at `row` and `column` continues in the next row.
    fn is_open_to_next_row(&self, row: usize, column: usize) -> bool {
        let (Some([_, border]), Some([left, right])) = (self.row(row), self.column(column)) else {
            return false;
        };
        let is_last = row.saturating_add(2) >= self.rows.len();
        !is_last && !is_drawn(&self.lines.along, border, f32::midpoint(left, right))
    }

    /// Joins places without a border between them to cells.
    fn into_grid(self) -> Option<RuledGrid> {
        let rows = self.rows.len().checked_sub(1)?;
        let columns = self.columns.len().checked_sub(1)?;
        let mut cells: Vec<GridCell> = Vec::new();
        let mut is_taken = vec![false; rows.checked_mul(columns)?];
        for row in 0..rows {
            for column in 0..columns {
                let place = row.checked_mul(columns)?.checked_add(column)?;
                if is_taken.get(place).copied()? {
                    continue;
                }
                let cell = self.cell(row, column)?;
                for row in row..row.checked_add(cell.row_span)? {
                    let start = row.checked_mul(columns)?.checked_add(column)?;
                    let end = start.checked_add(cell.column_span)?;
                    is_taken.get_mut(start..end)?.fill(true);
                }
                cells.push(cell);
            }
        }
        (cells.len() > 1).then_some(RuledGrid {
            rows,
            columns,
            cells,
            bounds: self.bounds,
        })
    }

    /// The cell that starts at `row` and `column`, as far as it is a rectangle.
    fn cell(&self, row: usize, column: usize) -> Option<GridCell> {
        let mut last_column = column;
        while self.is_open_to_next_column(row, last_column) {
            last_column = last_column.checked_add(1)?;
        }
        let mut last_row = row;
        while self.continues_below(last_row, column, last_column) {
            last_row = last_row.checked_add(1)?;
        }
        let [left, _] = self.column(column)?;
        let [_, right] = self.column(last_column)?;
        let [top, _] = self.row(row)?;
        let [_, bottom] = self.row(last_row)?;
        Some(GridCell {
            row,
            column,
            row_span: last_row.checked_sub(row)?.checked_add(1)?,
            column_span: last_column.checked_sub(column)?.checked_add(1)?,
            area: Rect {
                left,
                top,
                right,
                bottom,
            },
        })
    }

    /// Whether the cell from `column` to `last_column` continues in the row after `row`.
    fn continues_below(&self, row: usize, column: usize, last_column: usize) -> bool {
        if !(column..=last_column).all(|column| self.is_open_to_next_row(row, column)) {
            return false;
        }
        let next = row.saturating_add(1);
        (column..last_column).all(|column| self.is_open_to_next_column(next, column))
    }
}

/// The places of the borders that `lines` stand for, in ascending order. `start` and `end` are
/// those of the lines across them, which reach farther when a side is open.
fn borders(lines: &[RulingLine], start: f32, end: f32) -> Vec<f32> {
    let mut places: Vec<_> = lines.iter().map(|line| line.place).collect();
    places.sort_by(f32::total_cmp);
    let has_open_start = places
        .first()
        .is_none_or(|first| first - start > LEAST_OPEN_SIDE);
    let has_open_end = places
        .last()
        .is_none_or(|last| end - last > LEAST_OPEN_SIDE);
    if has_open_start {
        places.insert(0, start);
    }
    if has_open_end {
        places.push(end);
    }
    places.dedup_by(|place, before| *place - *before <= BORDER_WIDTH);
    places
}

/// Whether one of `lines` draws the border at `border`, where it passes `place`.
fn is_drawn(lines: &[RulingLine], border: f32, place: f32) -> bool {
    lines
        .iter()
        .any(|line| (line.place - border).abs() <= BORDER_WIDTH && line.reaches(place, LARGEST_GAP))
}
