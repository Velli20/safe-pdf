//! What a redaction removes from one page.

use pdf_graphics::{ConvexArea, quad::Quad, transform::Transform};
use pdf_page_content::{TextGlyph, TextQuery};

use crate::redaction_tree::PartKind;

/// What is removed from the content of a page, or from content without a page.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ContentTargets<'a> {
    /// The areas to clear, in page space.
    pub(crate) areas: &'a [ConvexArea],
    /// The areas of images behind or in front of removed text, which can show it as well.
    pub(crate) image_areas: &'a [ConvexArea],
    /// The texts to remove.
    pub(crate) texts: &'a [TextQuery],
}

impl ContentTargets<'_> {
    /// Whether what is removed depends on where the content is.
    pub(crate) fn depends_on_place(&self) -> bool {
        !self.areas.is_empty() || !self.image_areas.is_empty()
    }

    /// What of it is removed from a stream drawn as `kind`. Nothing is known about where the cells
    /// of patterns are.
    pub(crate) fn within(self, kind: PartKind) -> Self {
        match kind {
            PartKind::Form | PartKind::SoftMask => self,
            PartKind::Pattern => Self {
                areas: &[],
                image_areas: &[],
                texts: self.texts,
            },
        }
    }

    /// Whether one of the texts occurs in `text`.
    pub(crate) fn is_in(&self, text: &str) -> bool {
        self.texts.iter().any(|query| query.occurs_in(text))
    }
}

/// How much larger than its cell a glyph counts, in fractions of the height of the cell.
const CELL_MARGIN: f32 = 0.02;
/// The least that it counts larger, in text space.
const LEAST_MARGIN: f32 = 0.01;

/// The part of the page that `glyph` covers, whose text space `text_to_page` maps to it. It is never
/// empty, so that marks without a width count as well.
pub(crate) fn covered_quad(glyph: &TextGlyph, text_to_page: &Transform) -> Quad {
    let cell = glyph.cell.normalized();
    let margin = (cell.height().max(cell.width()) * CELL_MARGIN).max(LEAST_MARGIN);
    Quad::from(cell.inset(-margin)).transformed(text_to_page)
}
