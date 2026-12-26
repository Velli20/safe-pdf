//! Drawing of tables.

use std::ops::Range;

use pdf_graphics::{pdf_path::PdfPath, point::Point};

use crate::{
    content_canvas::ContentCanvas,
    error::WriteResult,
    layout_drawing::{BlockElement, ContentDrawing, PageCanvas, Tagging},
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
    pub(crate) element: BlockElement,
}

impl TableDrawing<'_> {
    /// Draws the header, the rows and the rules, with the top left corner at `origin`.
    ///
    /// # Errors
    /// Fails when a font or structure element is not one of the document.
    pub(crate) fn draw(&self, origin: Point, page: &mut PageCanvas<'_, '_>) -> WriteResult<()> {
        let header_role = StructureRole::TableHeader(HeaderScope::Column);
        let header = &self.table.header;
        let header_rows = 0..header.heights.len();
        let tagging = self.element.contents();
        // Artifacts do not contain each other.
        let is_artifact = matches!(self.element, BlockElement::Artifact);
        if self.repeats_header && !is_artifact && !header.heights.is_empty() {
            let marks = &mut *page.marks;
            page.canvas.artifact(|canvas| {
                let tagging = Tagging::Artifact;
                let page = &mut PageCanvas { canvas, marks };
                self.draw_rows(header, &header_rows, &header_role, origin, tagging, page)
            })?;
        } else {
            self.draw_rows(header, &header_rows, &header_role, origin, tagging, page)?;
        }
        let body_origin = Point::new(origin.x, origin.y - header.height());
        let body = &self.table.body;
        let body_role = StructureRole::TableData;
        self.draw_rows(body, self.rows, &body_role, body_origin, tagging, page)?;

        if is_artifact {
            self.draw_rules(origin, page.canvas);
            return Ok(());
        }
        if self.table.border.is_none() {
            return Ok(());
        }
        page.canvas.artifact(|canvas| {
            self.draw_rules(origin, canvas);
            Ok(())
        })
    }

    /// Draws the content of `rows` of `section`, whose cells have the role `role`.
    fn draw_rows(
        &self,
        section: &MeasuredRows<'_>,
        rows: &Range<usize>,
        role: &StructureRole,
        origin: Point,
        tagging: Tagging,
        page: &mut PageCanvas<'_, '_>,
    ) -> WriteResult<()> {
        let padding = self.table.padding;
        let mut top = origin.y;
        for row in rows.clone() {
            let row_element = StructureElement::new(StructureRole::TableRow);
            let row_element = BlockElement::new(tagging.add(row_element, page.canvas));
            for cell in section.row_cells(row) {
                let mut element = StructureElement::new(role.clone());
                element.cell_span = cell.span;
                let element = row_element.contents().add(element, page.canvas);
                let origin = Point::new(origin.x + cell.left + padding, top - padding);
                let tagging = BlockElement::new(element).contents();
                ContentDrawing::new(&cell.content, tagging).draw_whole(origin, page)?;
            }
            top -= section.rows_height(&(row..row.saturating_add(1)));
        }
        Ok(())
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
            fill: None,
            stroke: Some(border.clone()),
        };
        canvas.draw_path(&path, &paint);
    }
}
