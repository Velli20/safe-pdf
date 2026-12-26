//! Drawing of laid out content.

use std::collections::BTreeMap;

use pdf_graphics::{point::Point, rect::Rect};

use crate::{
    content_canvas::ContentCanvas,
    error::WriteResult,
    layout_block::{MeasuredBlock, MeasuredBlockKind, MeasuredContent, MeasuredLabel},
    layout_flow::Figure,
    layout_line::Line,
    layout_link::{NamedPlace, PageMarks},
    layout_pagination::{BlockPart, PlacedPart},
    layout_table_drawing::TableDrawing,
    layout_text_drawing::LinesDrawing,
    structure_role::StructureRole,
    structure_tree::{StructureElement, StructureElementId},
};

/// A page that is drawn.
pub(crate) struct PageCanvas<'a, 'd> {
    /// Draws the content.
    pub(crate) canvas: &'a mut ContentCanvas<'d>,
    /// Collects the links and named places.
    pub(crate) marks: &'a mut PageMarks,
}

/// How drawn content relates to the logical structure.
#[derive(Clone, Copy)]
pub(crate) enum Tagging {
    /// New elements are added below this one, or at the top level.
    Below(Option<StructureElementId>),
    /// The content is part of an artifact.
    Artifact,
}

impl Tagging {
    /// Adds `element` where the tagging says, unless that is an artifact.
    pub(crate) fn add(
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
pub(crate) enum BlockElement {
    /// This element.
    Known(StructureElementId),
    /// Nothing, since the block is part of an artifact.
    Artifact,
}

impl BlockElement {
    /// The element, unless the block is part of an artifact.
    pub(crate) fn new(element: Option<StructureElementId>) -> Self {
        element.map_or(Self::Artifact, Self::Known)
    }

    /// The tagging of what the block contains.
    pub(crate) fn contents(self) -> Tagging {
        match self {
            Self::Known(element) => Tagging::Below(Some(element)),
            Self::Artifact => Tagging::Artifact,
        }
    }

    /// Runs `draw` with its output as content of the element.
    pub(crate) fn tag(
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

/// What a block that is being drawn is tagged as, which it keeps on the next page.
#[derive(Default)]
struct BlockTags {
    /// The element of the block, once a part of it was drawn.
    element: Option<BlockElement>,
    /// The elements of its links, by the position of the first run of each.
    links: BTreeMap<usize, StructureElementId>,
}

/// Draws measured content.
pub(crate) struct ContentDrawing<'a> {
    /// The content.
    content: &'a MeasuredContent<'a>,
    /// Where the elements of the content are added.
    tagging: Tagging,
    /// The tags of each block.
    blocks: Vec<BlockTags>,
    /// The element of each container something was drawn in.
    containers: Vec<Option<BlockElement>>,
}

impl<'a> ContentDrawing<'a> {
    /// Starts drawing `content`, which is tagged as `tagging` says.
    pub(crate) fn new(content: &'a MeasuredContent<'a>, tagging: Tagging) -> Self {
        Self {
            content,
            tagging,
            blocks: content
                .blocks
                .iter()
                .map(|_| BlockTags::default())
                .collect(),
            containers: vec![None; content.containers.len()],
        }
    }

    /// Draws `parts`, with the top left corner of the page's content at `origin`.
    ///
    /// # Errors
    /// Fails when a font or structure element is not one of the document.
    pub(crate) fn draw_parts(
        &mut self,
        parts: &[PlacedPart<'a>],
        origin: Point,
        page: &mut PageCanvas<'_, '_>,
    ) -> WriteResult<()> {
        for placed in parts {
            let origin = Point::new(origin.x, origin.y - placed.top);
            self.draw_part(placed.block, &placed.part, origin, page)?;
        }
        Ok(())
    }

    /// Draws all blocks below each other, with their top left corner at `origin`.
    ///
    /// # Errors
    /// Fails when a font or structure element is not one of the document.
    pub(crate) fn draw_whole(
        mut self,
        origin: Point,
        page: &mut PageCanvas<'_, '_>,
    ) -> WriteResult<()> {
        let mut top = origin.y;
        for (index, block) in self.content.blocks.iter().enumerate() {
            if let Some(part) = block.whole() {
                let origin = Point::new(origin.x, top - block.space_before());
                self.draw_part(index, &part, origin, page)?;
            }
            top -= block.height();
        }
        Ok(())
    }

    /// Draws `part` of the block at `index`. The top left corner of the content would be at
    /// `origin` if it started with the part.
    fn draw_part(
        &mut self,
        index: usize,
        part: &BlockPart<'_>,
        origin: Point,
        page: &mut PageCanvas<'_, '_>,
    ) -> WriteResult<()> {
        let Some(block) = self.content.blocks.get(index) else {
            return Ok(());
        };
        let block_origin = Point::new(origin.x + block.left, origin.y);
        let known = self.blocks.get(index).and_then(|tags| tags.element);
        let element = match known {
            Some(element) => element,
            None => {
                let baseline = part.first_baseline();
                for label in &block.labels {
                    self.draw_label(label, baseline, origin, page)?;
                }
                let Some(element) = part.structure_element() else {
                    return Ok(());
                };
                let tagging = self.container_tagging(block.container, page.canvas);
                let element = BlockElement::new(tagging.add(element, page.canvas));
                part.mark_destination(block_origin, element, page.marks);
                element
            }
        };
        let Some(tags) = self.blocks.get_mut(index) else {
            return Ok(());
        };
        tags.element = Some(element);
        part.draw(block_origin, element, &mut tags.links, page)
    }

    /// Draws `label` with the first line of its item, whose baseline is `baseline` below
    /// `origin`, or else with its top at `origin`.
    fn draw_label(
        &mut self,
        label: &MeasuredLabel,
        baseline: Option<f32>,
        origin: Point,
        page: &mut PageCanvas<'_, '_>,
    ) -> WriteResult<()> {
        let tagging = self.container_tagging(Some(label.item), page.canvas);
        let element = StructureElement::new(StructureRole::ListLabel);
        let element = BlockElement::new(tagging.add(element, page.canvas));
        let baseline = baseline.unwrap_or_else(|| label.line.baseline());
        let origin = Point::new(origin.x + label.left, origin.y - baseline);
        element.tag(page.canvas, |canvas| label.line.draw(origin, canvas))
    }

    /// The tagging of what is directly in `container`, whose element is added when it has
    /// none yet.
    fn container_tagging(
        &mut self,
        container: Option<usize>,
        canvas: &mut ContentCanvas<'_>,
    ) -> Tagging {
        let Some(position) = container else {
            return self.tagging;
        };
        if let Some(element) = self.containers.get(position).copied().flatten() {
            return element.contents();
        }
        let Some(container) = self.content.containers.get(position) else {
            return self.tagging;
        };
        let parent = self.container_tagging(container.parent, canvas);
        let element = StructureElement::new(container.role.clone());
        let element = BlockElement::new(parent.add(element, canvas));
        if let Some(slot) = self.containers.get_mut(position) {
            *slot = Some(element);
        }
        element.contents()
    }
}

impl BlockPart<'_> {
    /// The element of the block, unless it has none of its own.
    fn structure_element(&self) -> Option<StructureElement> {
        let role = match self {
            Self::Lines { paragraph, .. } => paragraph.role.clone(),
            Self::Rows { .. } => StructureRole::Table,
            Self::Figure(_) => StructureRole::Figure,
            Self::LabelOnly => return None,
        };
        let mut element = StructureElement::new(role);
        if let Self::Figure(figure) = self {
            element
                .alternative_text
                .clone_from(&figure.alternative_text);
        }
        Some(element)
    }

    /// The distance from the top to the baseline of the first line, if the part is text.
    fn first_baseline(&self) -> Option<f32> {
        match self {
            Self::Lines { lines, .. } => lines.first().map(Line::baseline),
            _ => None,
        }
    }

    /// Adds the name of a paragraph that starts at `origin` to `marks`. An artifact can be
    /// repeated, so its names are left out.
    fn mark_destination(&self, origin: Point, element: BlockElement, marks: &mut PageMarks) {
        let Self::Lines { paragraph, .. } = self else {
            return;
        };
        if matches!(element, BlockElement::Artifact) {
            return;
        }
        if let Some(name) = &paragraph.destination {
            marks.places.push(NamedPlace {
                name: name.clone(),
                position: origin,
            });
        }
    }

    /// Draws the part with its top left corner at `origin`. `links` has the elements of the
    /// block's links.
    fn draw(
        &self,
        origin: Point,
        element: BlockElement,
        links: &mut BTreeMap<usize, StructureElementId>,
        page: &mut PageCanvas<'_, '_>,
    ) -> WriteResult<()> {
        match self {
            Self::Lines { paragraph, lines } => LinesDrawing {
                paragraph,
                lines,
                origin,
            }
            .draw(element, links, page),
            Self::Figure(figure) => element.tag(page.canvas, |canvas| {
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
            .draw(origin, page),
            Self::LabelOnly => Ok(()),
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

impl MeasuredBlock<'_> {
    /// The whole block as one part, unless it draws nothing.
    fn whole(&self) -> Option<BlockPart<'_>> {
        match &self.kind {
            MeasuredBlockKind::Paragraph(measured) => Some(BlockPart::Lines {
                paragraph: measured.paragraph,
                lines: &measured.lines,
            }),
            MeasuredBlockKind::Table(table) => Some(BlockPart::Rows {
                table,
                rows: 0..table.body.heights.len(),
                repeats_header: false,
            }),
            MeasuredBlockKind::Figure(figure) => Some(BlockPart::Figure(figure)),
            MeasuredBlockKind::LabelOnly(_) => Some(BlockPart::LabelOnly),
            MeasuredBlockKind::Spacer(_) | MeasuredBlockKind::PageBreak => None,
        }
    }

    /// The space above what the block draws.
    fn space_before(&self) -> f32 {
        match &self.kind {
            MeasuredBlockKind::Paragraph(measured) => measured.paragraph.style.space_before,
            _ => 0.0,
        }
    }
}
