//! Drawing of laid out content.

use std::ops::Range;

use pdf_graphics::{pdf_path::PdfPath, point::Point, rect::Rect};

use crate::{
    content_canvas::ContentCanvas,
    error::WriteResult,
    layout_area::ContentArea,
    layout_block::MeasuredBlock,
    layout_flow::Figure,
    layout_line::Line,
    layout_pagination::{BlockPart, PlacedPart},
    layout_table_measure::{MeasuredCell, MeasuredRows, MeasuredTable},
    path_paint::PathPaint,
    structure_role::{HeaderScope, StructureRole},
    structure_tree::{StructureElement, StructureElementId},
};

/// How drawn content relates to the logical structure.
#[derive(Clone, Copy)]
enum Tagging {
    /// New elements are added below this one, or at the top level.
    Below(Option<StructureElementId>),
    /// The content is part of an artifact.
    Artifact,
}

impl Tagging {
    /// Adds `element` where the tagging says, unless that is an artifact.
    fn add(
        self,
        element: StructureElement,
        canvas: &mut ContentCanvas<'_>,
    ) -> Option<StructureElementId> {
        match self {
            Self::Below(parent) => Some(canvas.assets().structure.add(parent, element)),
            Self::Artifact => None,
        }
    }
}

/// What a block is tagged as.
#[derive(Clone, Copy)]
enum BlockElement {
    /// This element.
    Known(StructureElementId),
    /// Nothing, since the block is part of an artifact.
    Artifact,
}

impl BlockElement {
    /// The element, unless the block is part of an artifact.
    fn new(element: Option<StructureElementId>) -> Self {
        element.map_or(Self::Artifact, Self::Known)
    }

    /// The tagging of what the block contains.
    fn contents(self) -> Tagging {
        match self {
            Self::Known(element) => Tagging::Below(Some(element)),
            Self::Artifact => Tagging::Artifact,
        }
    }

    /// Runs `draw` with its output as content of the element.
    fn tag(
        self,
        canvas: &mut ContentCanvas<'_>,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<()> {
        match self {
            Self::Known(element) => canvas.tagged(element, draw),
            Self::Artifact => draw(canvas),
        }
    }
}

/// Draws the pages of a flow.
pub(crate) struct FlowDrawing {
    /// Where the elements of the blocks are added.
    tagging: Tagging,
    /// The elements of the blocks drawn so far, which those continued on another page keep.
    elements: Vec<Option<BlockElement>>,
}

impl FlowDrawing {
    /// Starts drawing `block_count` blocks, whose elements are added below `parent`.
    pub(crate) fn new(parent: Option<StructureElementId>, block_count: usize) -> Self {
        Self {
            tagging: Tagging::Below(parent),
            elements: vec![None; block_count],
        }
    }

    /// Draws `parts` in `area` of a page.
    ///
    /// # Errors
    /// Fails when a font or structure element is not one of the document.
    pub(crate) fn draw(
        &mut self,
        parts: &[PlacedPart<'_>],
        area: &ContentArea,
        canvas: &mut ContentCanvas<'_>,
    ) -> WriteResult<()> {
        canvas.transform(&area.matrix);
        for placed in parts {
            let origin = Point::new(area.left, area.top - placed.top);
            let known = self.elements.get(placed.block).copied().flatten();
            let element = known.unwrap_or_else(|| placed.part.add_element(self.tagging, canvas));
            if let Some(slot) = self.elements.get_mut(placed.block) {
                *slot = Some(element);
            }
            placed.part.draw(origin, element, canvas)?;
        }
        Ok(())
    }
}

impl BlockPart<'_> {
    /// Adds the element of the block.
    fn add_element(&self, tagging: Tagging, canvas: &mut ContentCanvas<'_>) -> BlockElement {
        let element = match self {
            Self::Lines { paragraph, .. } => StructureElement::new(paragraph.role.clone()),
            Self::Rows { .. } => StructureElement::new(StructureRole::Table),
            Self::Figure(figure) => {
                let mut element = StructureElement::new(StructureRole::Figure);
                element
                    .alternative_text
                    .clone_from(&figure.alternative_text);
                element
            }
        };
        BlockElement::new(tagging.add(element, canvas))
    }

    /// Draws the part with its top left corner at `origin`.
    fn draw(
        &self,
        origin: Point,
        element: BlockElement,
        canvas: &mut ContentCanvas<'_>,
    ) -> WriteResult<()> {
        match self {
            Self::Lines { lines, .. } => lines.draw(origin, element, canvas),
            Self::Figure(figure) => element.tag(canvas, |canvas| {
                canvas.draw_image(figure.image, &figure.bounds(origin));
                Ok(())
            }),
            Self::Rows {
                table,
                rows,
                repeats_header,
            } => TableDrawing {
                table,
                rows,
                repeats_header: *repeats_header,
                element,
            }
            .draw(origin, canvas),
        }
    }
}

impl Figure {
    /// The bounds of the image with its top left corner at `origin`.
    fn bounds(&self, origin: Point) -> Rect {
        Rect {
            left: origin.x,
            top: origin.y - self.size.height,
            right: origin.x + self.size.width,
            bottom: origin.y,
        }
    }
}

/// Lines drawn below each other.
trait DrawnLines {
    /// Draws the lines as content of `element`, with their top left corner at `origin`.
    fn draw(
        &self,
        origin: Point,
        element: BlockElement,
        canvas: &mut ContentCanvas<'_>,
    ) -> WriteResult<()>;
}

impl DrawnLines for [Line] {
    fn draw(
        &self,
        origin: Point,
        element: BlockElement,
        canvas: &mut ContentCanvas<'_>,
    ) -> WriteResult<()> {
        if self.iter().all(|line| line.runs.is_empty()) {
            return Ok(());
        }
        element.tag(canvas, |canvas| {
            let mut top = origin.y;
            for line in self {
                line.draw(Point::new(origin.x, top - line.baseline()), canvas)?;
                top -= line.height;
            }
            Ok(())
        })
    }
}

impl MeasuredCell<'_> {
    /// Draws the content below each other, with its top left corner at `origin`.
    fn draw(
        &self,
        origin: Point,
        tagging: Tagging,
        canvas: &mut ContentCanvas<'_>,
    ) -> WriteResult<()> {
        let mut top = origin.y;
        for block in &self.blocks {
            if let Some(part) = block.whole() {
                let element = part.add_element(tagging, canvas);
                let origin = Point::new(origin.x, top - block.space_before());
                part.draw(origin, element, canvas)?;
            }
            top -= block.height();
        }
        Ok(())
    }
}

impl MeasuredBlock<'_> {
    /// The whole block as one part, unless it draws nothing.
    fn whole(&self) -> Option<BlockPart<'_>> {
        match self {
            Self::Paragraph(measured) => Some(BlockPart::Lines {
                paragraph: measured.paragraph,
                lines: &measured.lines,
            }),
            Self::Table(table) => Some(BlockPart::Rows {
                table,
                rows: 0..table.body.heights.len(),
                repeats_header: false,
            }),
            Self::Figure(figure) => Some(BlockPart::Figure(figure)),
            Self::Spacer(_) | Self::PageBreak => None,
        }
    }

    /// The space above what the block draws.
    fn space_before(&self) -> f32 {
        match self {
            Self::Paragraph(measured) => measured.paragraph.style.space_before,
            _ => 0.0,
        }
    }
}

/// Draws the rows of a table that are on one page.
struct TableDrawing<'a> {
    /// The table.
    table: &'a MeasuredTable<'a>,
    /// The rows of the body.
    rows: &'a Range<usize>,
    /// Whether the header was shown on a page before.
    repeats_header: bool,
    /// What the table is tagged as.
    element: BlockElement,
}

impl TableDrawing<'_> {
    /// Draws the header, the rows and the rules, with the top left corner at `origin`.
    fn draw(&self, origin: Point, canvas: &mut ContentCanvas<'_>) -> WriteResult<()> {
        let header_role = StructureRole::TableHeader(HeaderScope::Column);
        let header = &self.table.header;
        let header_rows = 0..header.heights.len();
        let tagging = self.element.contents();
        // Artifacts do not contain each other.
        let is_artifact = matches!(self.element, BlockElement::Artifact);
        if self.repeats_header && !is_artifact && !header.heights.is_empty() {
            canvas.artifact(|canvas| {
                let tagging = Tagging::Artifact;
                self.draw_rows(header, &header_rows, &header_role, origin, tagging, canvas)
            })?;
        } else {
            self.draw_rows(header, &header_rows, &header_role, origin, tagging, canvas)?;
        }
        let body_origin = Point::new(origin.x, origin.y - header.height());
        let body = &self.table.body;
        let body_role = StructureRole::TableData;
        self.draw_rows(body, self.rows, &body_role, body_origin, tagging, canvas)?;

        if is_artifact {
            self.draw_rules(origin, canvas);
            return Ok(());
        }
        if self.table.border.is_none() {
            return Ok(());
        }
        canvas.artifact(|canvas| {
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
        canvas: &mut ContentCanvas<'_>,
    ) -> WriteResult<()> {
        let padding = self.table.padding;
        let mut top = origin.y;
        for row in rows.clone() {
            let row_element = StructureElement::new(StructureRole::TableRow);
            let row_element = BlockElement::new(tagging.add(row_element, canvas));
            for cell in section.row_cells(row) {
                let mut element = StructureElement::new(role.clone());
                element.cell_span = cell.span;
                let element = row_element.contents().add(element, canvas);
                let origin = Point::new(origin.x + cell.left + padding, top - padding);
                cell.draw(origin, BlockElement::new(element).contents(), canvas)?;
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
