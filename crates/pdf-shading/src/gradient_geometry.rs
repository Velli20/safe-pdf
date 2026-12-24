//! Where the colors of a gradient run.

use pdf_graphics::point::Point;

/// The line or circles a gradient runs along, its `/Coords` entry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GradientGeometry {
    /// Along the line between two points.
    Axial {
        /// Where the gradient starts.
        start: Point,
        /// Where the gradient ends.
        end: Point,
    },
    /// Between two circles.
    Radial {
        /// The center of the starting circle.
        start: Point,
        /// The radius of the starting circle.
        start_radius: f32,
        /// The center of the ending circle.
        end: Point,
        /// The radius of the ending circle.
        end_radius: f32,
    },
}
