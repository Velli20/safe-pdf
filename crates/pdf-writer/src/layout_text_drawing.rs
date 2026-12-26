//! Drawing of paragraphs.

use std::collections::BTreeMap;

use pdf_graphics::{point::Point, quad::Quad};

use crate::{
    error::WriteResult,
    layout_drawing::{BlockElement, PageCanvas},
    layout_line::{Line, LineRun},
    layout_link::PlacedLink,
    layout_paragraph::Paragraph,
    structure_role::StructureRole,
    structure_tree::{StructureElement, StructureElementId},
};

/// Draws lines of a paragraph below each other.
pub(crate) struct LinesDrawing<'a> {
    /// The paragraph.
    pub(crate) paragraph: &'a Paragraph,
    /// The lines.
    pub(crate) lines: &'a [Line],
    /// The top left corner of the lines.
    pub(crate) origin: Point,
}

/// A run of a line with its place on the page.
struct PlacedRun<'a> {
    /// The run.
    run: &'a LineRun,
    /// The line it is part of.
    line: &'a Line,
    /// Where the baseline of the line starts.
    origin: Point,
}

impl LinesDrawing<'_> {
    /// Draws the lines as content of `element`, and their links as content of the elements
    /// `links`, which are added when a link starts.
    ///
    /// # Errors
    /// Fails when a font or structure element is not one of the document.
    pub(crate) fn draw(
        &self,
        element: BlockElement,
        links: &mut BTreeMap<usize, StructureElementId>,
        page: &mut PageCanvas<'_, '_>,
    ) -> WriteResult<()> {
        let runs = self.runs();
        for runs in runs.chunk_by(|run, next| run.run.link == next.run.link) {
            let link = runs.first().and_then(|placed| placed.run.link);
            let element = match (link, element) {
                (Some(link), BlockElement::Known(parent)) => {
                    let link_element = *links.entry(link).or_insert_with(|| {
                        let element = StructureElement::new(StructureRole::Link);
                        page.canvas.assets().structure.add(Some(parent), element)
                    });
                    self.mark_link(link, link_element, runs, page);
                    BlockElement::Known(link_element)
                }
                _ => element,
            };
            element.tag(page.canvas, |canvas| {
                runs.iter()
                    .try_for_each(|placed| placed.run.draw(placed.origin, canvas))
            })?;
        }
        Ok(())
    }

    /// The runs of all lines. Those of a line with links are in logical order, since that is
    /// the order links and the text around them are read in.
    fn runs(&self) -> Vec<PlacedRun<'_>> {
        let mut placed = Vec::new();
        let mut top = self.origin.y;
        for line in self.lines {
            let origin = Point::new(self.origin.x, top - line.baseline());
            let mut runs: Vec<_> = line.runs.iter().collect();
            if runs.iter().any(|run| run.link.is_some()) {
                runs.sort_by_key(|run| run.start);
            }
            placed.extend(runs.into_iter().map(|run| PlacedRun { run, line, origin }));
            top -= line.height;
        }
        placed
    }

    /// Adds the areas of `runs` to the link that starts with the run at `link` and has the
    /// structure element `element`.
    fn mark_link(
        &self,
        link: usize,
        element: StructureElementId,
        runs: &[PlacedRun<'_>],
        page: &mut PageCanvas<'_, '_>,
    ) {
        let linked_runs = self.paragraph.runs.get(link..).unwrap_or_default();
        let Some(link) = linked_runs.first().and_then(|run| run.link.as_ref()) else {
            return;
        };
        for area in runs.iter().filter_map(PlacedRun::area) {
            page.marks.add_link_area(element, area, || {
                PlacedLink::new(element, link, linked_runs)
            });
        }
    }
}

impl PlacedRun<'_> {
    /// The area of the run between the top and bottom of the line's text, unless it is empty.
    fn area(&self) -> Option<Quad> {
        let left = self.origin.x + self.run.extent.left;
        let right = left + self.run.extent.width;
        let top = self.origin.y + self.line.ascent;
        let bottom = self.origin.y + self.line.descent;
        if left >= right || bottom >= top {
            return None;
        }
        Some(Quad {
            corners: [
                Point::new(left, top),
                Point::new(right, top),
                Point::new(right, bottom),
                Point::new(left, bottom),
            ],
        })
    }
}
