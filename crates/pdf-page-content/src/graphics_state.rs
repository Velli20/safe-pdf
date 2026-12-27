//! The graphics state that objects are painted in.

use std::sync::Arc;

use pdf_font::pdf_font_handle::PdfFontHandle;
use pdf_graphics::{TextRenderingMode, rect::Rect, transform::Transform};
use pdf_text_engine::{text_position::TextPosition, text_style::TextStyle};

/// The operators that set a current color. Repeating them selects it again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ColorSource {
    /// The operator that chose the color space, and with it a color; `None` for the black a
    /// page starts with.
    pub space: Option<usize>,
    /// The operator that then chose another color of that space.
    pub color: Option<usize>,
}

impl ColorSource {
    /// Records that `operator` chose a color space.
    pub(crate) fn select_space(&mut self, operator: usize) {
        *self = Self {
            space: Some(operator),
            color: None,
        };
    }
}

/// The part of the graphics state that tells where objects are and how to restore it.
#[derive(Clone)]
pub(crate) struct GraphicsState {
    /// Maps user space to page space.
    pub(crate) transform: Transform,
    /// Bounds of what can be painted; `None` before anything restricts it.
    pub(crate) clip: Option<ClipBounds>,
    /// The width of stroked lines.
    pub(crate) line_width: f32,
    /// The color of filled content.
    pub(crate) fill: ColorSource,
    /// The color of stroked content.
    pub(crate) stroke: ColorSource,
    /// Where text is shown next.
    pub(crate) position: TextPosition,
    /// The size and spacing of text.
    pub(crate) style: TextStyle,
    /// How text is painted.
    pub(crate) rendering_mode: TextRenderingMode,
    /// The font, if a usable one is selected.
    pub(crate) font: Option<Arc<PdfFontHandle>>,
    /// The operator that selected the font.
    pub(crate) font_operator: Option<usize>,
}

impl Default for GraphicsState {
    fn default() -> Self {
        Self {
            transform: Transform::identity(),
            clip: None,
            line_width: 1.0,
            fill: ColorSource::default(),
            stroke: ColorSource::default(),
            position: TextPosition::default(),
            style: TextStyle::default(),
            rendering_mode: TextRenderingMode::default(),
            font: None,
            font_operator: None,
        }
    }
}

/// Bounds of the current clip in page space.
#[derive(Debug, Clone, Copy)]
pub(crate) enum ClipBounds {
    /// Nothing can be painted.
    Empty,
    /// Only the inside can be painted.
    Inside(Rect),
}

impl GraphicsState {
    /// Restricts painting to `bounds`, the extent of a clip path in page space.
    pub(crate) fn clip_to(&mut self, bounds: Option<Rect>) {
        let inside = bounds.and_then(|bounds| self.visible(bounds));
        self.clip = Some(inside.map_or(ClipBounds::Empty, ClipBounds::Inside));
    }

    /// The part of `bounds` inside the clip, if any.
    pub(crate) fn visible(&self, bounds: Rect) -> Option<Rect> {
        match self.clip {
            None => bounds.is_valid().then_some(bounds),
            Some(ClipBounds::Empty) => None,
            Some(ClipBounds::Inside(clip)) => clip.intersection(&bounds),
        }
    }
}
