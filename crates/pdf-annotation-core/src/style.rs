//! Device-independent annotation style hosts present; appearance streams are never executed.
use pdf_graphics::color::Color;
use serde::{Deserialize, Serialize};

/// Stroke width used when a resolved style has no positive border width.
const DEFAULT_STROKE_WIDTH: f32 = 1.0;

/// Horizontal alignment of annotation text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
#[serde(rename_all = "snake_case")]
pub enum Alignment {
    /// Align to the left edge.
    #[default]
    Left,
    /// Center each line.
    Center,
    /// Align to the right edge.
    Right,
}

impl Alignment {
    /// The space left of content that leaves `free` of the available width unused.
    #[must_use]
    pub fn offset(self, free: f32) -> f32 {
        match self {
            Self::Left => 0.0,
            Self::Center => free / 2.0,
            Self::Right => free,
        }
    }

    /// The empty cells before the first character of comb text that leaves `free` cells
    /// unused; centered text is nearer the left when they cannot be divided evenly.
    #[must_use]
    pub fn leading_cells(self, free: u32) -> u32 {
        match self {
            Self::Left => 0,
            Self::Center => free / 2,
            Self::Right => free,
        }
    }
}

/// Native style in page units, retaining floating-point color precision.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct ResolvedStyle {
    /// Text or stroke sRGB color with channels in the range zero through one; transparent
    /// for an empty PDF color array.
    pub color: Color,
    /// Optional interior fill.
    pub background: Option<Color>,
    /// Optional border color.
    pub border_color: Option<Color>,
    /// Nonnegative border width in page units.
    pub border_width: f32,
    /// Nonnegative dash lengths; `None` is solid.
    pub dash: Option<Vec<f32>>,
    /// Opacity in the range zero through one.
    pub opacity: f32,
    /// Positive font size in page units.
    pub font_size: f32,
    /// Host-facing font family or generic fallback.
    pub font_family: String,
    /// Horizontal text alignment.
    pub alignment: Alignment,
}

impl Default for ResolvedStyle {
    fn default() -> Self {
        Self {
            color: Color::from_rgb(0.0, 0.0, 0.0),
            background: None,
            border_color: None,
            border_width: 0.0,
            dash: None,
            opacity: 1.0,
            font_size: 12.0,
            font_family: "sans-serif".into(),
            alignment: Alignment::Left,
        }
    }
}

impl ResolvedStyle {
    /// Returns the positive border width, or one page unit when no positive width is set.
    /// This preserves the outline fallback; it does not validate the style.
    pub fn stroke_width(&self) -> f32 {
        if self.border_width > 0.0 {
            self.border_width
        } else {
            DEFAULT_STROKE_WIDTH
        }
    }

    /// How far a stroke extends to each side of the path it is centered on.
    pub(crate) fn stroke_overhang(&self) -> f32 {
        self.stroke_width() / 2.0
    }
}
