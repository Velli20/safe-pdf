//! Paint properties shared by canvas and text rendering operations.

use std::sync::Arc;

use crate::{
    AlphaConstant, BlendMode, DashPattern, LineCap, LineJoin, TextRenderingMode, color::Color,
};

// The PDF specification's initial graphics state sets both stroking and non-stroking colors to
// black.
const DEFAULT_COLOR: Color = Color::from_rgb(0.0, 0.0, 0.0);
// The PDF specification's initial graphics state defines a line width of one user-space unit.
const DEFAULT_LINE_WIDTH: f32 = 1.0;
// The PDF specification's initial graphics state defines a miter limit of ten.
const DEFAULT_MITER_LIMIT: f32 = 10.0;

/// Paint properties used for paths and text glyphs.
#[derive(Debug, Clone, PartialEq)]
pub struct CanvasPaint {
    /// Color used for stroking paths and glyph outlines.
    pub stroke_color: Color,
    /// Color used for filling paths and glyph interiors.
    pub fill_color: Color,
    /// Line width in user-space units.
    pub line_width: f32,
    /// Miter limit used for stroked joins.
    pub miter_limit: f32,
    /// Shape used at the ends of open stroked subpaths.
    pub line_cap: LineCap,
    /// Shape used at stroked path joins.
    pub line_join: LineJoin,
    /// Optional dash pattern. `None` represents a solid stroke.
    ///
    /// Shared so saving the graphics state does not copy the intervals.
    pub dash_pattern: Option<Arc<DashPattern>>,
    /// Compositing blend mode. `None` represents [`BlendMode::Normal`].
    pub blend_mode: Option<BlendMode>,
    /// PDF text painting and clipping mode.
    pub rendering_mode: TextRenderingMode,
}

impl CanvasPaint {
    /// Returns the stroking alpha constant (`CA`).
    pub const fn stroke_alpha(&self) -> AlphaConstant {
        AlphaConstant::new(self.stroke_color.a)
    }

    /// Returns the non-stroking alpha constant (`ca`).
    pub const fn fill_alpha(&self) -> AlphaConstant {
        AlphaConstant::new(self.fill_color.a)
    }

    /// Replaces the stroking alpha constant (`CA`) while keeping the stroking color.
    pub const fn set_stroke_alpha(&mut self, alpha: AlphaConstant) {
        self.stroke_color = self.stroke_color.with_alpha(alpha.value());
    }

    /// Replaces the non-stroking alpha constant (`ca`) while keeping the non-stroking color.
    pub const fn set_fill_alpha(&mut self, alpha: AlphaConstant) {
        self.fill_color = self.fill_color.with_alpha(alpha.value());
    }

    /// Replaces the stroking color while keeping the current stroking alpha constant.
    ///
    /// PDF colors carry no alpha; the alpha constant (`CA`) is a separate graphics state
    /// parameter that a color operator does not change.
    pub fn set_stroke_color(&mut self, color: Color) {
        self.stroke_color = Color {
            a: self.stroke_color.a,
            ..color
        };
    }

    /// Replaces the non-stroking color while keeping the current non-stroking alpha constant.
    ///
    /// PDF colors carry no alpha; the alpha constant (`ca`) is a separate graphics state
    /// parameter that a color operator does not change.
    pub fn set_fill_color(&mut self, color: Color) {
        self.fill_color = Color {
            a: self.fill_color.a,
            ..color
        };
    }
}

impl Default for CanvasPaint {
    fn default() -> Self {
        Self {
            stroke_color: DEFAULT_COLOR,
            fill_color: DEFAULT_COLOR,
            line_width: DEFAULT_LINE_WIDTH,
            miter_limit: DEFAULT_MITER_LIMIT,
            line_cap: LineCap::Butt,
            line_join: LineJoin::Miter,
            dash_pattern: None,
            blend_mode: None,
            rendering_mode: TextRenderingMode::Fill,
        }
    }
}
