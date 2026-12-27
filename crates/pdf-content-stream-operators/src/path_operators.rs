//! Construction of paths by content stream operators.

use pdf_graphics::{
    bezier::elevate_quadratic,
    pdf_path::{PathVerb, PdfPath},
    point::Point,
};

use crate::variants::PdfOperatorVariant;

impl PdfOperatorVariant {
    /// Appends the operators that construct `path` to `operators`. PDF has no quadratic
    /// curves, so they are raised to cubic ones.
    pub fn append_path(path: &PdfPath, operators: &mut Vec<Self>) {
        let mut subpath_start = Point::default();
        let mut current = Point::default();
        for verb in &path.verbs {
            match *verb {
                PathVerb::MoveTo { x, y } => {
                    current = Point::new(x, y);
                    subpath_start = current;
                    operators.push(Self::MoveTo { x, y });
                }
                PathVerb::LineTo { x, y } => {
                    current = Point::new(x, y);
                    operators.push(Self::LineTo { x, y });
                }
                PathVerb::CubicTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x3,
                    y3,
                } => {
                    current = Point::new(x3, y3);
                    operators.push(Self::CurveTo {
                        x1,
                        y1,
                        x2,
                        y2,
                        x3,
                        y3,
                    });
                }
                PathVerb::QuadTo { x1, y1, x2, y2 } => {
                    let end = Point::new(x2, y2);
                    let [first, second] = elevate_quadratic(current, Point::new(x1, y1), end);
                    current = end;
                    operators.push(Self::CurveTo {
                        x1: first.x,
                        y1: first.y,
                        x2: second.x,
                        y2: second.y,
                        x3: end.x,
                        y3: end.y,
                    });
                }
                PathVerb::Close => {
                    current = subpath_start;
                    operators.push(Self::ClosePath);
                }
            }
        }
    }
}
