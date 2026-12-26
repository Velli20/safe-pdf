//! Drawing of tables.

use std::ops::Range;

use pdf_graphics::{pdf_path::PdfPath, point::Point};

use crate::{
    content_canvas::ContentCanvas,
    error::WriteResult,
    layout_drawing::{ContentDrawing, PageCanvas, Tagging},
    layout_table_measure::{MeasuredRows, MeasuredTable},
    path_paint::PathPaint,
    structure_role::{HeaderScope, StructureRole},
    structure_tree::StructureElement,
};

/// Draws the rows of a table that are on one page.
pub(crate) struct TableDrawing<'a> {
    /// The table.
    pub(crate) table: &'a MeasuredTable<'a>,
    /// The rows of the body.
    pub(crate) rows: &'a Range<usize>,
    /// Whether the header was shown on a page before.
    pub(crate) repeats_header: bool,
    /// What the table is tagged as.
    pub(crate) tagging: Tagging,
}

/// Rows of the header or body of a table.
struct TableSection<'a> {
    /// The header or body.
    measured: &'a MeasuredRows<'a>,
    /// The rows of it that are drawn.
    rows: Range<usize>,
    /// The role of the cells.
    cell_role: StructureRole,
    /// The space between the edges of a cell and its content.
    padding: f32,
    /// Where the elements of the rows are added.
    tagging: Tagging,
}

impl TableSection<'_> {
    /// Draws the content of the rows, with their top left corner at `origin`.
    fn draw(&self, origin: Point, page: &mut PageCanvas<'_, '_>) -> WriteResult<()> {
        let mut top = origin.y;
        for row in self.rows.clone() {
            let element = StructureElement::new(StructureRole::TableRow);
            let row_tagging = self.tagging.add(element, page.canvas);
            for cell in self.measured.row_cells(row) {
                let mut element = StructureElement::new(self.cell_role.clone());
                element.cell_span = cell.span;
                let tagging = row_tagging.add(element, page.canvas);
                let origin = Point::new(origin.x + cell.left + self.padding, top - self.padding);
                ContentDrawing::new(&cell.content, tagging).draw_whole(origin, page)?;
            }
            top -= self.measured.rows_height(&(row..row.saturating_add(1)));
        }
        Ok(())
    }
}

impl TableDrawing<'_> {
    /// Draws the header, the rows and the rules, with the top left corner at `origin`.
    ///
    /// # Errors
    /// Fails when a font or structure element is not one of the document.
    pub(crate) fn draw(&self, origin: Point, page: &mut PageCanvas<'_, '_>) -> WriteResult<()> {
        let header = TableSection {
            measured: &self.table.header,
            rows: 0..self.table.header.heights.len(),
            cell_role: StructureRole::TableHeader(HeaderScope::Column),
            padding: self.table.padding,
            tagging: self.tagging,
        };
        let body = TableSection {
            measured: &self.table.body,
            rows: self.rows.clone(),
            cell_role: StructureRole::TableData,
            ..header
        };
        // Artifacts do not contain each other.
        let is_artifact = matches!(self.tagging, Tagging::Artifact);
        if self.repeats_header && !is_artifact && !header.rows.is_empty() {
            let header = TableSection {
                tagging: Tagging::Artifact,
                ..header
            };
            page.artifact(|page| header.draw(origin, page))?;
        } else {
            header.draw(origin, page)?;
        }
        let body_origin = Point::new(origin.x, origin.y - self.table.header.height());
        body.draw(body_origin, page)?;

        if is_artifact || self.table.border.is_none() {
            self.draw_rules(origin, page.canvas);
            return Ok(());
        }
        page.canvas.artifact(|canvas| {
            self.draw_rules(origin, canvas);
            Ok(())
        })
    }

    /// Draws the rules around and between the cells.
    fn draw_rules(&self, origin: Point, canvas: &mut ContentCanvas<'_>) {
        let Some(border) = self.table.border else {
            return;
        };
        let header = &self.table.header;
        let body = &self.table.body;
        let height = header.height() + body.rows_height(self.rows);
        if height <= 0.0 {
            return;
        }
        let mut path = PdfPath::default();
        path.rect(origin.x, origin.y - height, self.table.width, height);
        let mut top = origin.y;
        let header_rows = 0..header.heights.len();
        for (section, rows) in [(header, &header_rows), (body, self.rows)] {
            for row in rows.clone() {
                for cell in section.row_cells(row) {
                    let left = origin.x + cell.left;
                    // The outline has the other edges.
                    if top < origin.y {
                        path.move_to(left, top);
                        path.line_to(origin.x + cell.right, top);
                    }
                    if cell.column > 0 {
                        path.move_to(left, top);
                        path.line_to(left, top - section.rows_height(&cell.rows()));
                    }
                }
                top -= section.rows_height(&(row..row.saturating_add(1)));
            }
        }
        let paint = PathPaint {
            stroke: Some(border.clone()),
            ..PathPaint::default()
        };
        canvas.draw_path(&path, &paint);
    }
}
