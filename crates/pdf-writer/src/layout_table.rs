//! Tables.

use crate::{layout_flow::Block, path_paint::PathStroke};

/// The width of a table column.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ColumnWidth {
    /// A width in points.
    Fixed(f32),
    /// A share of the width left by the other columns.
    Share(f32),
    /// As wide as its content is without breaking lines. Such columns are narrowed in
    /// proportion when the table does not fit. Cells covering several columns do not count.
    Content,
}

/// One cell of a table.
#[derive(Debug, Clone, PartialEq)]
pub struct TableCell {
    /// What the cell holds, from top to bottom. Page breaks are not allowed.
    pub content: Vec<Block>,
    /// The number of columns it covers.
    pub column_span: usize,
    /// The number of rows it covers.
    pub row_span: usize,
}

impl TableCell {
    /// A cell of one column and row.
    #[must_use]
    pub fn new(content: Vec<Block>) -> Self {
        Self {
            content,
            column_span: 1,
            row_span: 1,
        }
    }
}

/// One row of a table.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableRow {
    /// The cells, from left to right. Columns covered by a cell of a row above are skipped,
    /// and those left over are empty.
    pub cells: Vec<TableCell>,
}

/// A table, which may continue over several pages. It is divided between rows, except those
/// joined by a cell that covers both.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    /// The columns.
    pub columns: Vec<ColumnWidth>,
    /// The header rows, repeated at the top of each page the table continues on.
    pub header: Vec<TableRow>,
    /// The body rows.
    pub body: Vec<TableRow>,
    /// The space between a cell's edges and its content, in points.
    pub cell_padding: f32,
    /// The rules between cells, if any.
    pub border: Option<PathStroke>,
}
