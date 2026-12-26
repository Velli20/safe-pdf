//! Tables with known dimensions.

use std::ops::Range;

use crate::{
    error::WriteResult,
    layout_block::{BlockMeasurer, MeasuredBlock},
    layout_table::{Table, TableRow},
    layout_table_grid::TableGrid,
    path_paint::PathStroke,
    structure_tree::CellSpan,
};

/// A cell with known dimensions.
pub(crate) struct MeasuredCell<'a> {
    /// The first row it covers.
    pub(crate) row: usize,
    /// The first column it covers.
    pub(crate) column: usize,
    /// The rows and columns it covers.
    pub(crate) span: CellSpan,
    /// The distance from the left edge of the table.
    pub(crate) left: f32,
    /// The distance of its right edge from the left edge of the table.
    pub(crate) right: f32,
    /// The content, from top to bottom.
    pub(crate) blocks: Vec<MeasuredBlock<'a>>,
    /// The height the content needs, with the space around it.
    height: f32,
}

/// Consecutive rows with known dimensions.
pub(crate) struct MeasuredRows<'a> {
    /// The cells by row, then by column.
    pub(crate) cells: Vec<MeasuredCell<'a>>,
    /// The height of each row.
    pub(crate) heights: Vec<f32>,
}

impl<'a> MeasuredRows<'a> {
    /// Finds the height of `row_count` rows with the cells `cells`.
    fn new(cells: Vec<MeasuredCell<'a>>, row_count: usize) -> Self {
        let mut rows = Self {
            cells: Vec::new(),
            heights: vec![0.0; row_count],
        };
        for cell in cells.iter().filter(|cell| cell.span.rows == 1) {
            rows.grow(cell);
        }
        // A cell that covers several rows makes the last one higher when they do not suffice.
        for cell in cells.iter().filter(|cell| cell.span.rows > 1) {
            rows.grow(cell);
        }
        rows.cells = cells;
        rows
    }

    /// Makes the rows of `cell` high enough for it.
    fn grow(&mut self, cell: &MeasuredCell<'_>) {
        let missing = cell.height - self.rows_height(&cell.rows());
        let last = cell.rows().last();
        if let Some(height) = last.and_then(|row| self.heights.get_mut(row)) {
            *height += missing.max(0.0);
        }
    }

    /// The height of all rows.
    pub(crate) fn height(&self) -> f32 {
        self.heights.iter().sum()
    }

    /// The height of the rows `rows`.
    pub(crate) fn rows_height(&self, rows: &Range<usize>) -> f32 {
        self.heights
            .get(rows.clone())
            .unwrap_or_default()
            .iter()
            .sum()
    }

    /// The cells that start in `row`.
    pub(crate) fn row_cells(&self, row: usize) -> &[MeasuredCell<'a>] {
        let start = self.cells.partition_point(|cell| cell.row < row);
        let end = self.cells.partition_point(|cell| cell.row <= row);
        self.cells.get(start..end).unwrap_or_default()
    }

    /// The rows, divided wherever no cell covers those on both sides.
    fn groups(&self) -> Vec<Range<usize>> {
        let mut groups = Vec::new();
        let mut start = 0_usize;
        let mut end = 0_usize;
        for row in 0..self.heights.len() {
            if row == end && row > start {
                groups.push(start..end);
                start = row;
            }
            end = self
                .row_cells(row)
                .iter()
                .map(|cell| cell.rows().end)
                .fold(end.max(row.saturating_add(1)), usize::max);
        }
        if end > start {
            groups.push(start..end);
        }
        groups
    }
}

impl MeasuredCell<'_> {
    /// The rows it covers.
    pub(crate) fn rows(&self) -> Range<usize> {
        self.row..self.row.saturating_add(self.span.rows)
    }
}

/// A table with known dimensions.
pub(crate) struct MeasuredTable<'a> {
    /// The rows repeated on every page.
    pub(crate) header: MeasuredRows<'a>,
    /// The other rows.
    pub(crate) body: MeasuredRows<'a>,
    /// The rows of the body that have to stay together.
    pub(crate) groups: Vec<Range<usize>>,
    /// The width.
    pub(crate) width: f32,
    /// The space between a cell's edges and its content.
    pub(crate) padding: f32,
    /// The rules between cells.
    pub(crate) border: Option<&'a PathStroke>,
}

impl BlockMeasurer<'_> {
    /// Measures `table`, which is at most `width` wide.
    ///
    /// # Errors
    /// Fails when it is wider or invalid.
    pub(crate) fn measure_table<'b>(
        &self,
        table: &'b Table,
        width: f32,
    ) -> WriteResult<MeasuredTable<'b>> {
        let edges = self.column_edges(table, width)?;
        let body = self.measure_rows(&table.body, table, &edges)?;
        Ok(MeasuredTable {
            header: self.measure_rows(&table.header, table, &edges)?,
            groups: body.groups(),
            body,
            width: edges.last().copied().unwrap_or_default(),
            padding: table.cell_padding,
            border: table.border.as_ref(),
        })
    }

    /// Measures `rows` of `table`, whose columns have the edges `edges`.
    fn measure_rows<'b>(
        &self,
        rows: &'b [TableRow],
        table: &Table,
        edges: &[f32],
    ) -> WriteResult<MeasuredRows<'b>> {
        let grid = TableGrid::new(rows, table.columns.len())?;
        let edge = |column: usize| edges.get(column).copied().unwrap_or_default();
        let cells = grid
            .cells
            .into_iter()
            .map(|cell| {
                let left = edge(cell.column);
                let right = edge(cell.column.saturating_add(cell.span.columns));
                let padding = table.cell_padding * 2.0;
                let blocks = self.measure_all(cell.content, right - left - padding)?;
                let height: f32 = blocks.iter().map(MeasuredBlock::height).sum();
                Ok(MeasuredCell {
                    row: cell.row,
                    column: cell.column,
                    span: cell.span,
                    left,
                    right,
                    height: height + padding,
                    blocks,
                })
            })
            .collect::<WriteResult<Vec<_>>>()?;
        Ok(MeasuredRows::new(cells, grid.row_count))
    }
}
