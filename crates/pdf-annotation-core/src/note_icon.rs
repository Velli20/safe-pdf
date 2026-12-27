//! The icon that stands for a text note.

use pdf_graphics::{pdf_path::PdfPath, point::Point, polyline::Polyline, rect::Rect};

/// The outline of the speech bubble with its tip at the bottom, ending where it starts.
const BUBBLE: [Point; 8] = [
    Point { x: 0.5, y: 4.5 },
    Point { x: 0.5, y: 19.5 },
    Point { x: 19.5, y: 19.5 },
    Point { x: 19.5, y: 4.5 },
    Point { x: 8.5, y: 4.5 },
    Point { x: 6.5, y: 0.5 },
    Point { x: 4.5, y: 4.5 },
    Point { x: 0.5, y: 4.5 },
];
/// The heights of the lines of writing.
const WRITING: [f32; 3] = [15.75, 12.0, 8.25];

/// A speech bubble with lines of writing, for a line 1 unit wide. `y` points up.
pub struct NoteIcon;

impl NoteIcon {
    /// The square the icon is designed in, with its lower-left corner at the origin.
    pub const BOUNDS: Rect = Rect::new(20.0, 20.0);

    /// The bubble and the lines across it, to be both filled and stroked.
    #[must_use]
    pub fn path() -> PdfPath {
        let mut path = Polyline::new(BUBBLE.to_vec(), false).to_pdf_path();
        for height in WRITING {
            path.move_to(2.5, height);
            path.line_to(17.5, height);
        }
        path
    }
}
