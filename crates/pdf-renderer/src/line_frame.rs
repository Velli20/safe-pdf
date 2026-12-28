//! The direction that a line of text runs in.

use pdf_graphics::{geometry::Bounds, point::Point, quad::Quad, rect::Rect, transform::Transform};

/// How much the directions of two glyphs on one line can differ, as the sine of the angle.
const LARGEST_TURN: f32 = 0.02;

/// Device space turned so that text runs along the horizontal axis, and its descender side has
/// the larger vertical coordinates.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LineFrame {
    /// Maps coordinates in this frame to device space.
    to_device: Transform,
    /// Maps device space to this frame.
    from_device: Transform,
}

impl LineFrame {
    /// The frame of the text that a glyph with the reading-order `cell` belongs to; `None` when
    /// the cell has no width to tell the direction from.
    pub(crate) fn of(cell: &Quad) -> Option<Self> {
        let [start, end, _, below] = cell.corners;
        let along = Point::new(end.x - start.x, end.y - start.y);
        let length = along.x.hypot(along.y);
        if !length.is_normal() {
            return None;
        }
        let along = Point::new(along.x / length, along.y / length);
        let height = (below.y - start.y) * along.x - (below.x - start.x) * along.y;
        // Mirrored text has its descender side on the other side of the line.
        let side = 1.0_f32.copysign(height);
        let to_device =
            Transform::from_row(along.x, along.y, -along.y * side, along.x * side, 0.0, 0.0);
        let from_device = to_device.try_inverse().ok()?;
        Some(Self {
            to_device,
            from_device,
        })
    }

    /// The rectangle around `cell` in this frame.
    pub(crate) fn extent(&self, cell: &Quad) -> Option<Rect> {
        cell.transformed(&self.from_device).bounds()
    }

    /// The device-space quad of `extent`, in reading order.
    pub(crate) fn quad(&self, extent: Rect) -> Quad {
        Quad::from(extent).transformed(&self.to_device)
    }

    /// Whether `other` runs in the same direction.
    pub(crate) fn is_parallel_to(&self, other: &Self) -> bool {
        let (a, b) = (&self.to_device, &other.to_device);
        let cosine = a.sx * b.sx + a.ky * b.ky;
        let sine = a.sx * b.ky - a.ky * b.sx;
        cosine > 0.0 && sine.abs() <= LARGEST_TURN
    }
}
