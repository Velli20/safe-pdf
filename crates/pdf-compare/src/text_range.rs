//! Part of the text of a document.

use pdf_graphics::{point::Point, quad::Quad};

/// The widest gap that an area spans, in fractions of its height.
const WIDEST_GAP: f32 = 2.0;
/// How much text on one line can turn, as the sine of the angle.
const LARGEST_TURN: f32 = 0.01;

/// Words that follow each other, and where they are.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TextRange {
    /// The text, with a space wherever a line ends. The hyphen of a word that is divided at the
    /// end of a line is kept.
    pub text: String,
    /// The areas it covers, in reading order. It can continue on other pages.
    pub areas: Vec<TextArea>,
}

/// An area that text covers.
#[derive(Debug, Clone, PartialEq)]
pub struct TextArea {
    /// The zero-based index of the page.
    pub page: usize,
    /// The area in page space, which is the default user space of the page. It turns with the
    /// text.
    pub quad: Quad,
}

impl TextRange {
    /// Whether it has no words.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
}

/// The directions of a line of text, with the origin where the text starts.
struct LineAxes {
    /// The start of the text.
    origin: Point,
    /// The direction the text runs in, with length one.
    along: Point,
    /// The height of the text.
    height: f32,
}

impl LineAxes {
    /// The axes of text in `quad`; `None` when it has no extent.
    fn of(quad: &Quad) -> Option<Self> {
        let [start, end, _, above] = quad.corners;
        let length = (end.x - start.x).hypot(end.y - start.y);
        let height = (above.x - start.x).hypot(above.y - start.y);
        (length > 0.0 && height > 0.0).then(|| Self {
            origin: start,
            along: Point::new((end.x - start.x) / length, (end.y - start.y) / length),
            height,
        })
    }

    /// How far `point` is along the line.
    fn distance_along(&self, point: Point) -> f32 {
        (point.x - self.origin.x) * self.along.x + (point.y - self.origin.y) * self.along.y
    }

    /// How far `point` is from the lower edge of the line.
    fn distance_across(&self, point: Point) -> f32 {
        (point.y - self.origin.y) * self.along.x - (point.x - self.origin.x) * self.along.y
    }
}

impl TextArea {
    /// This area together with `next`; `None` unless that continues it on the same line in the
    /// same size.
    pub(crate) fn extended_by(&self, next: &Self) -> Option<Self> {
        if self.page != next.page {
            return None;
        }
        let line = LineAxes::of(&self.quad)?;
        let next_line = LineAxes::of(&next.quad)?;
        let turn = line.along.x * next_line.along.y - line.along.y * next_line.along.x;
        let is_level = line.distance_across(next_line.origin).abs() <= 0.1 * line.height;
        let is_as_high = (line.height - next_line.height).abs() <= 0.1 * line.height;
        if turn.abs() > LARGEST_TURN || !is_level || !is_as_high {
            return None;
        }
        let [start, end, end_above, start_above] = self.quad.corners;
        let [next_start, next_end, next_end_above, next_start_above] = next.quad.corners;
        let gap = |from: Point, to: Point| line.distance_along(to) - line.distance_along(from);
        let widest = WIDEST_GAP * line.height;
        let corners = if (-0.5 * line.height..=widest).contains(&gap(end, next_start)) {
            [start, next_end, next_end_above, start_above]
        } else if (-0.5 * line.height..=widest).contains(&gap(next_end, start)) {
            // Text from right to left.
            [next_start, end, end_above, next_start_above]
        } else {
            return None;
        };
        Some(Self {
            page: self.page,
            quad: Quad { corners },
        })
    }
}
