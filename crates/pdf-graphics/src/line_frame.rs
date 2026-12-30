//! The direction that a line of text runs in.

use crate::{geometry::Bounds, point::Point, quad::Quad, rect::Rect, transform::Transform};

/// Device or page space turned so that text runs along the horizontal axis, and its descender side
/// has the larger vertical coordinates.
#[derive(Debug, Clone, Copy)]
pub struct LineFrame {
    /// Maps coordinates in this frame to the space it was made in.
    to_device: Transform,
    /// Maps that space to this frame.
    from_device: Transform,
}

impl LineFrame {
    /// How much the directions of two texts on one line can differ, as the sine of the angle.
    pub const LARGEST_TURN: f32 = 0.02;

    /// The frame of the text that a glyph with the reading-order `cell` belongs to; `None` when
    /// the cell has no width to tell the direction from.
    #[must_use]
    pub fn of(cell: &Quad) -> Option<Self> {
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

    /// Maps the space the frame was made in to it, without scaling.
    #[must_use]
    pub fn transform(&self) -> &Transform {
        &self.from_device
    }

    /// The rectangle around `cell` in this frame.
    #[must_use]
    pub fn extent(&self, cell: &Quad) -> Option<Rect> {
        cell.transformed(&self.from_device).bounds()
    }

    /// The quad of `extent` in the space the frame was made in, in reading order.
    #[must_use]
    pub fn quad(&self, extent: Rect) -> Quad {
        Quad::from(extent).transformed(&self.to_device)
    }

    /// Whether `other` runs in the same direction, with its descender side on the same side.
    #[must_use]
    pub fn is_parallel_to(&self, other: &Self) -> bool {
        let (a, b) = (&self.to_device, &other.to_device);
        let cosine = a.sx * b.sx + a.ky * b.ky;
        let sine = a.sx * b.ky - a.ky * b.sx;
        let is_same_side = a.kx * b.kx + a.sy * b.sy > 0.0;
        cosine > 0.0 && is_same_side && sine.abs() <= Self::LARGEST_TURN
    }
}
