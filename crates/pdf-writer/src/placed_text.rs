//! Text of an object that is laid out again.

use std::ops::Range;

use pdf_graphics::{PaintMode, PaintTarget, point::Point, transform::Transform};
use pdf_page_content::PageObject;

use crate::{color::ColorSpec, replacement_fonts::PreparedText};

/// The text of an object after it was laid out again.
#[derive(Debug, Clone)]
pub(crate) struct ObjectLayout {
    /// The parts that are shown. Glyphs that are in none of them are removed.
    pub(crate) parts: Vec<PlacedText>,
    /// Whether it no longer shows the same text.
    pub(crate) changes_text: bool,
}

/// Part of the text of an object and where it is shown.
#[derive(Debug, Clone)]
pub(crate) struct PlacedText {
    /// What is shown.
    pub(crate) content: PlacedContent,
    /// Where it starts on its baseline, in page space.
    pub(crate) start: Point,
    /// How much larger it is than the other text of the object.
    pub(crate) scale: f32,
    /// Its color, if it is not that of the object.
    pub(crate) color: Option<ColorSpec>,
}

impl PlacedText {
    /// Whether it looks as the object did before.
    pub(crate) fn keeps_look(&self) -> bool {
        self.color.is_none() && !self.is_scaled()
    }

    /// Whether it has another size than the object.
    pub(crate) fn is_scaled(&self) -> bool {
        self.scale != 1.0
    }

    /// The matrix that shows it in an object whose text starts with `start`. `from_page` maps page
    /// space to the user space of the object.
    pub(crate) fn text_matrix(&self, start: &Transform, from_page: &Transform) -> Transform {
        let origin = from_page.map_point(self.start);
        let mut matrix = Transform::from_scale(self.scale, self.scale);
        matrix.concat(&start.linear());
        Transform {
            tx: origin.x,
            ty: origin.y,
            ..matrix
        }
    }

    /// Where a glyph of a [`PlacedContent::Kept`] is shown that was at `point` in page space, when
    /// the first one was at `origin`.
    pub(crate) fn place(&self, origin: Point, point: Point) -> Point {
        Point::new(
            self.start.x + self.scale * (point.x - origin.x),
            self.start.y + self.scale * (point.y - origin.y),
        )
    }
}

/// What a [`PlacedText`] shows.
#[derive(Debug, Clone)]
pub(crate) enum PlacedContent {
    /// Glyphs of the object, with the distances between them.
    Kept {
        /// The glyphs.
        glyphs: Range<usize>,
        /// Where the first of them was, in page space.
        origin: Point,
    },
    /// New text.
    New(PreparedText),
}

/// What the color of text is used for.
pub(crate) trait TextColorTarget {
    /// The interior, or the outline of text that only has that.
    fn color_target(&self) -> PaintTarget;
}

impl TextColorTarget for PageObject {
    fn color_target(&self) -> PaintTarget {
        if self.kind.paint_mode() == Some(PaintMode::Stroke) {
            PaintTarget::Stroke
        } else {
            PaintTarget::Fill
        }
    }
}
