//! How paths are filled and stroked.

use pdf_content_stream_operators::variants::PdfOperatorVariant;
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

impl PathPaint {
    /// Fills the interior, by the nonzero winding rule.
    #[must_use]
    pub fn filled(color: impl Into<ColorSpec>) -> Self {
        Self {
            fill: Some(PathFill::winding(color)),
            stroke: None,
        }
    }

    /// Strokes the outline with a line of the style `line`.
    #[must_use]
    pub fn stroked(color: impl Into<ColorSpec>, line: LineStyle) -> Self {
        Self {
            fill: None,
            stroke: Some(PathStroke {
                color: color.into(),
                line,
            }),
        }
    }

    /// The operator that paints the current path, or `None` when nothing is drawn.
    pub(crate) fn operator(&self) -> Option<PdfOperatorVariant> {
        let Some(fill) = &self.fill else {
            return self
                .stroke
                .is_some()
                .then_some(PdfOperatorVariant::StrokePath);
        };
        let strokes = self.stroke.is_some();
        Some(match fill.rule {
            PathFillType::Winding if strokes => PdfOperatorVariant::FillAndStrokePathNonZero,
            PathFillType::Winding => PdfOperatorVariant::FillPathNonZero,
            PathFillType::EvenOdd if strokes => PdfOperatorVariant::FillAndStrokePathEvenOdd,
            PathFillType::EvenOdd => PdfOperatorVariant::FillPathEvenOdd,
        })
    }
}

/// The fill of a path's interior.
#[derive(Debug, Clone, PartialEq)]
pub struct PathFill {
    /// The fill color.
    pub color: ColorSpec,
    /// What counts as the interior.
    pub rule: PathFillType,
}

impl PathFill {
    /// A fill by the nonzero winding rule.
    #[must_use]
    pub fn winding(color: impl Into<ColorSpec>) -> Self {
        Self {
            color: color.into(),
            rule: PathFillType::Winding,
        }
    }
}

/// The stroke of a path's outline.
#[derive(Debug, Clone, PartialEq)]
pub struct PathStroke {
    /// The stroke color.
    pub color: ColorSpec,
    /// The line parameters.
    pub line: LineStyle,
}
