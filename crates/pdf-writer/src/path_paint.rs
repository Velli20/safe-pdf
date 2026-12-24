//! How paths are filled and stroked.

use pdf_graphics::{LineStyle, PathFillType};

use crate::color::ColorSpec;

/// The fill and stroke of a path. A path with neither draws nothing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PathPaint {
    /// The fill of the interior.
    pub fill: Option<PathFill>,
    /// The stroke of the outline, drawn over the fill.
    pub stroke: Option<PathStroke>,
}

/// The fill of a path's interior.
#[derive(Debug, Clone, PartialEq)]
pub struct PathFill {
    /// The fill color.
    pub color: ColorSpec,
    /// What counts as the interior.
    pub rule: PathFillType,
}

/// The stroke of a path's outline.
#[derive(Debug, Clone, PartialEq)]
pub struct PathStroke {
    /// The stroke color.
    pub color: ColorSpec,
    /// The line parameters.
    pub line: LineStyle,
}
