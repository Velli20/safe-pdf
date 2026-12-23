//! Tables.

use crate::{layout_flow::Block, path_paint::PathStroke};

/// The width of a table column.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ColumnWidth {
    /// A width in points.
    Fixed(f32),
    /// A share of the width left by the other columns.
    Share(f32),
    /// As wide as its content needs.
    Content,
}

/// One cell of a table.
#[derive(Debug, Clone, PartialEq)]
pub struct TableCell {
    /// What the cell holds.
    pub content: Vec<Block>,
    /// The number of columns it covers.
    pub column_span: usize,
    /// The number of rows it covers.
    pub row_span: usize,
}

/// One row of a table.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableRow {
    /// The cells, from the start side.
    pub cells: Vec<TableCell>,
}

/// A table, which may continue over several pages.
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
