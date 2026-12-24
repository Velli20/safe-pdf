//! Paint properties shared by canvas and text rendering operations.

use crate::{AlphaConstant, BlendMode, LineStyle, TextRenderingMode, color::Color};

// The PDF specification's initial graphics state sets both stroking and non-stroking colors to
// black.
const DEFAULT_COLOR: Color = Color::from_rgb(0.0, 0.0, 0.0);

/// Paint properties used for paths and text glyphs.
#[derive(Debug, Clone, PartialEq)]
pub struct CanvasPaint {
    /// Color used for stroking paths and glyph outlines.
    pub stroke_color: Color,
    /// Color used for filling paths and glyph interiors.
    pub fill_color: Color,
    /// Line parameters used for stroking.
    pub line: LineStyle,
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
            line: LineStyle::default(),
            blend_mode: None,
            rendering_mode: TextRenderingMode::Fill,
        }
    }
}
