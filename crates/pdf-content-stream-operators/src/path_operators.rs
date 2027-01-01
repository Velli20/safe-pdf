//! Construction of paths by content stream operators.

use pdf_graphics::{
    PaintMode, PathFillType,
    bezier::elevate_quadratic,
    pdf_path::{PathVerb, PdfPath},
    point::Point,
};

use crate::variants::PdfOperatorVariant;

/// How an operator paints the current path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathPainting {
    /// Whether it fills the path, strokes it or does both.
    pub mode: PaintMode,
    /// What is inside of the path when it is filled.
    pub fill_rule: PathFillType,
    /// Whether the path is closed first.
    pub closes: bool,
}

impl PdfOperatorVariant {
    /// How the operator paints the current path; `None` when it does not.
    pub fn path_painting(&self) -> Option<PathPainting> {
        let (mode, fill_rule, closes) = match self {
            Self::StrokePath => (PaintMode::Stroke, PathFillType::Winding, false),
            Self::CloseStrokePath => (PaintMode::Stroke, PathFillType::Winding, true),
            Self::FillPathNonZero => (PaintMode::Fill, PathFillType::Winding, false),
            Self::FillPathEvenOdd => (PaintMode::Fill, PathFillType::EvenOdd, false),
            Self::FillAndStrokePathNonZero => {
                (PaintMode::FillAndStroke, PathFillType::Winding, false)
            }
            Self::FillAndStrokePathEvenOdd => {
                (PaintMode::FillAndStroke, PathFillType::EvenOdd, false)
            }
            Self::CloseFillAndStrokePathNonZero => {
                (PaintMode::FillAndStroke, PathFillType::Winding, true)
            }
            Self::CloseFillAndStrokePathEvenOdd => {
                (PaintMode::FillAndStroke, PathFillType::EvenOdd, true)
            }
            _ => return None,
        };
        Some(PathPainting {
            mode,
            fill_rule,
            closes,
        })
    }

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
