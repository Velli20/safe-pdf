//! Positions of table cells.

use crate::{
    error::{WriteError, WriteResult},
    layout_flow::Block,
    layout_table::{TableCell, TableRow},
    structure_tree::CellSpan,
};

/// A cell with its place in the table.
pub(crate) struct GridCell<'a> {
    /// What the cell holds.
    pub(crate) content: &'a [Block],
    /// The first row it covers.
    pub(crate) row: usize,
    /// The first column it covers.
    pub(crate) column: usize,
    /// The rows and columns it covers.
    pub(crate) span: CellSpan,
}

/// The cells of consecutive rows. Together they cover every row and column.
pub(crate) struct TableGrid<'a> {
    /// The number of rows.
    pub(crate) row_count: usize,
    /// The cells by row, then by column.
    pub(crate) cells: Vec<GridCell<'a>>,
}

impl<'a> TableGrid<'a> {
    /// Places the cells of `rows` in a table with `column_count` columns.
    ///
    /// # Errors
    /// Fails when a cell covers nothing, overlaps another, reaches past the last row or
    /// column, or holds a page break.
    pub(crate) fn new(rows: &'a [TableRow], column_count: usize) -> WriteResult<Self> {
        let mut placement = GridPlacement {
            free_from: vec![0; column_count],
            row_count: rows.len(),
            cells: Vec::new(),
        };
        for (index, row) in rows.iter().enumerate() {
            placement.add_row(index, row)?;
        }
        Ok(Self {
            row_count: rows.len(),
            cells: placement.cells,
        })
    }
}

/// Finds the place of each cell.
struct GridPlacement<'a> {
    /// The first row in which each column is not covered by a cell above.
    free_from: Vec<usize>,
    /// The number of rows.
    row_count: usize,
    /// The cells placed so far.
    cells: Vec<GridCell<'a>>,
}

impl<'a> GridPlacement<'a> {
    /// Places the cells of `row`, which is at `index`.
    fn add_row(&mut self, index: usize, row: &'a TableRow) -> WriteResult<()> {
        let mut column = 0;
        for cell in &row.cells {
            column = self
                .free_column(index, column)
                .ok_or(WriteError::InvalidTable("a row has too many cells"))?;
            column = self.add_cell(index, column, cell)?;
        }
        while let Some(free) = self.free_column(index, column) {
            self.cells.push(GridCell {
                content: &[],
                row: index,
                column: free,
                span: CellSpan::default(),
            });
            column = free.saturating_add(1);
        }
        Ok(())
    }

    /// The first column from `start` that no cell above covers in `row`.
    fn free_column(&self, row: usize, start: usize) -> Option<usize> {
        self.free_from
            .iter()
            .enumerate()
            .skip(start)
            .find(|(_, free_from)| **free_from <= row)
            .map(|(column, _)| column)
    }

    /// Places `cell`, and returns the column after it.
    fn add_cell(&mut self, row: usize, column: usize, cell: &'a TableCell) -> WriteResult<usize> {
        let span = CellSpan {
            columns: cell.column_span,
            rows: cell.row_span,
        };
        if span.columns == 0 || span.rows == 0 {
            return Err(WriteError::InvalidTable("a cell covers no rows or columns"));
        }
        if cell.content.iter().any(Block::breaks_page) {
            return Err(WriteError::InvalidTable("a cell contains a page break"));
        }
        let row_end = row.saturating_add(span.rows);
        if row_end > self.row_count {
            return Err(WriteError::InvalidTable("a cell reaches past the last row"));
        }
        let column_end = column.saturating_add(span.columns);
        let covered =
            self.free_from
                .get_mut(column..column_end)
                .ok_or(WriteError::InvalidTable(
                    "a cell reaches past the last column",
                ))?;
        for free_from in covered {
            if *free_from > row {
                return Err(WriteError::InvalidTable("two cells overlap"));
            }
            *free_from = row_end;
        }
        self.cells.push(GridCell {
            content: &cell.content,
            row,
            column,
            span,
        });
        Ok(column_end)
    }
}
