//! Tables.

use pdf_graphics::rect::Rect;

use crate::text_paragraph::TextParagraph;

/// Text in rows and columns.
#[derive(Debug, Clone)]
pub struct TextTable {
    /// The extent in page space: that of the lines around the cells, or else that of the text.
    pub bounds: Rect,
    /// How many rows there are.
    pub rows: usize,
    /// How many columns there are.
    pub columns: usize,
    /// The cells by row and column. Places that no cell covers are empty.
    pub cells: Vec<TableCell>,
    /// Whether lines are drawn between the cells. Without them, the cells are a guess from how the
    /// text is aligned.
    pub is_ruled: bool,
}

/// The place of a cell in a table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct CellPlace {
    /// The index of its first row.
    pub row: usize,
    /// The index of its first column.
    pub column: usize,
    /// How many rows it takes, at least one.
    pub row_span: usize,
    /// How many columns it takes, at least one.
    pub column_span: usize,
}

/// A cell of a table.
#[derive(Debug, Clone)]
pub struct TableCell {
    /// Where it is. Columns are counted from the left.
    pub place: CellPlace,
    /// The text, from the first paragraph to the last.
    pub paragraphs: Vec<TextParagraph>,
}
