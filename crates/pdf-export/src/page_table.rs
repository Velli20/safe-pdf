//! Tables of a page.

use pdf_page_content::TextTable;

use crate::{
    document_block::{Table, TableCell},
    page_item::TextItem,
    rich_text_reader::RichTextReader,
};

impl Table {
    /// Reads `table`, one of the page that `reader` reads.
    pub(crate) fn read(table: &TextTable, reader: &mut RichTextReader<'_>) -> Self {
        let mut right_to_left = 0_usize;
        let mut paragraphs = 0_usize;
        let mut cells = Vec::with_capacity(table.cells.len());
        for cell in &table.cells {
            let text: Vec<_> = cell
                .paragraphs
                .iter()
                .filter_map(|paragraph| reader.read(paragraph))
                .collect();
            let is_right_to_left = text.iter().filter(|text| text.is_right_to_left);
            right_to_left = right_to_left.saturating_add(is_right_to_left.count());
            paragraphs = paragraphs.saturating_add(text.len());
            cells.push(TableCell {
                row: cell.row,
                column: cell.column,
                row_span: cell.row_span,
                column_span: cell.column_span,
                paragraphs: text.into_iter().map(TextItem::into_paragraph).collect(),
            });
        }
        let mut read = Self {
            rows: table.rows,
            columns: table.columns,
            header_rows: 0,
            cells,
            has_borders: table.is_ruled,
            is_right_to_left: right_to_left.saturating_mul(2) > paragraphs,
        };
        if read.is_right_to_left {
            read.reverse_columns();
        }
        read.header_rows = usize::from(read.has_header());
        read
    }

    /// Counts the columns from the other side.
    fn reverse_columns(&mut self) {
        for cell in &mut self.cells {
            let end = cell.column.saturating_add(cell.column_span);
            cell.column = self.columns.saturating_sub(end);
        }
        self.cells.sort_by_key(|cell| (cell.row, cell.column));
    }

    /// Whether the first row is a header, which is bold while the next one is not.
    fn has_header(&self) -> bool {
        let is_bold = |row: usize| {
            let cells = self.cells.iter().filter(move |cell| cell.row == row);
            let mut paragraphs = cells.flat_map(|cell| &cell.paragraphs).peekable();
            paragraphs.peek().is_some() && paragraphs.all(|paragraph| paragraph.text.is_bold())
        };
        is_bold(0) && self.rows > 1 && !is_bold(1)
    }
}
