mod alpha_constant;
pub mod bezier;
pub mod blend_mode;
mod bounds_accumulator;
pub mod canvas_paint;
mod cmyk_to_srgb;
pub mod color;
pub mod dash_pattern;
pub mod geometry;
mod image;
pub mod interval;
pub mod invertible_transform;
pub mod mask_mode;
pub mod pdf_path;
pub mod point;
pub mod polyline;
pub mod quad;
pub mod rect;
pub mod size;
pub mod transform;
pub mod viewport;

pub use alpha_constant::AlphaConstant;
pub use blend_mode::BlendMode;
pub use bounds_accumulator::BoundsAccumulator;
pub use canvas_paint::CanvasPaint;
pub use dash_pattern::DashPattern;
pub use geometry::{Bounds, Translate};
pub use image::{Image, ImageError};
pub use interval::Interval;
pub use mask_mode::MaskMode;
use num_derive::FromPrimitive;
pub use size::Size;

/// Specifies the shape to be used at the end of open subpaths when they are stroked.
#[derive(Debug, Clone, Copy, PartialEq, FromPrimitive)]
pub enum LineCap {
    /// The stroke ends exactly at the endpoint.
    Butt = 0,
    /// The stroke ends with a semicircular arc.
    Round = 1,
    /// The stroke ends with a square projecting beyond the endpoint.
    Square = 2,
}

impl LineCap {
    /// Returns the PDF integer code for this line cap style (`0`, `1`, or `2`).
    #[must_use]
    pub const fn as_pdf_code(self) -> u8 {
        match self {
            Self::Butt => 0,
            Self::Round => 1,
            Self::Square => 2,
        }
    }
}

/// Specifies the shape to be used at the corners of paths when they are stroked.
#[derive(Debug, Clone, Copy, PartialEq, FromPrimitive)]
pub enum LineJoin {
    /// Sharp corner or angled join.
    Miter = 0,
    /// Rounded join at the corner.
    Round = 1,
    /// Beveled (flattened) join at the corner.
    Bevel = 2,
}

impl LineJoin {
    /// Returns the PDF integer code for this line join style (`0`, `1`, or `2`).
    #[must_use]
    pub const fn as_pdf_code(self) -> u8 {
        match self {
            Self::Miter => 0,
            Self::Round => 1,
            Self::Bevel => 2,
        }
    }
}

/// Specifies how a path should be painted in PDF graphics operations.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum PaintMode {
    /// Fill the interior of the path.
    #[default]
    Fill,
    /// Stroke the outline of the path.
    Stroke,
    /// Fill the interior and stroke the outline of the path.
    FillAndStroke,
}

impl PaintMode {
    /// Returns whether the mode fills the path's interior.
    pub const fn fills(self) -> bool {
        matches!(self, Self::Fill | Self::FillAndStroke)
    }

    /// Returns whether the mode strokes the path's outline.
    pub const fn strokes(self) -> bool {
        matches!(self, Self::Stroke | Self::FillAndStroke)
    }
}

/// Determines the rule used to define the "inside" region of a path for filling operations.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PathFillType {
    /// Non-zero winding number rule: "inside" is computed by a non-zero sum of signed edge crossings.
    #[default]
    Winding,
    /// Even-odd rule: "inside" is computed by an odd number of edge crossings.
    EvenOdd,
}

// PDF-compatible mode used to paint and optionally clip glyph geometry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, FromPrimitive)]
pub enum TextRenderingMode {
    /// Fill glyph interiors.
    #[default]
    Fill,
    /// Stroke glyph outlines.
    Stroke,
    /// Fill and stroke glyph outlines.
    FillAndStroke,
    /// Advance text without painting it.
    Invisible,
    /// Fill glyphs and add their outlines to the text clip.
    FillAndClip,
    /// Stroke glyphs and add their outlines to the text clip.
    StrokeAndClip,
    /// Fill, stroke, and add glyph outlines to the text clip.
    FillStrokeAndClip,
    /// Add glyph outlines to the text clip without painting them.
    Clip,
}

impl TextRenderingMode {
    /// Returns how the mode paints glyph outlines, or `None` when it paints nothing.
    pub const fn paint_mode(self) -> Option<PaintMode> {
        match self {
            Self::Fill | Self::FillAndClip => Some(PaintMode::Fill),
            Self::Stroke | Self::StrokeAndClip => Some(PaintMode::Stroke),
            Self::FillAndStroke | Self::FillStrokeAndClip => Some(PaintMode::FillAndStroke),
            Self::Invisible | Self::Clip => None,
        }
    }

    /// Returns whether the mode adds glyph outlines to the text clip.
    pub const fn clips(self) -> bool {
        matches!(
            self,
            Self::FillAndClip | Self::StrokeAndClip | Self::FillStrokeAndClip | Self::Clip
        )
    }

    /// Returns the PDF integer code for this text rendering mode (`0..=7`).
    #[must_use]
    pub const fn as_pdf_code(self) -> u8 {
        match self {
            Self::Fill => 0,
            Self::Stroke => 1,
            Self::FillAndStroke => 2,
            Self::Invisible => 3,
            Self::FillAndClip => 4,
            Self::StrokeAndClip => 5,
            Self::FillStrokeAndClip => 6,
            Self::Clip => 7,
        }
    }
}

/// Represents the pixel format of image data in PDF graphics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    /// 8-bit per channel RGBA format.
    RGBA8888,
    /// Grayscale format with 8 bits per pixel.
    Gray8,
    /// Coverage of an image mask with 8 bits per pixel, painted in the current fill color.
    Alpha8,
}

impl PixelFormat {
    /// Returns the number of bytes one packed pixel occupies.
    pub fn bytes_per_pixel(self) -> usize {
        match self {
            Self::RGBA8888 => 4,
            Self::Gray8 | Self::Alpha8 => 1,
        }
    }

    /// Returns the packed byte length of `width` × `height` pixels, or `None` if it
    /// overflows `usize`.
    pub fn byte_len(self, width: usize, height: usize) -> Option<usize> {
        width
            .checked_mul(height)
            .and_then(|pixels| pixels.checked_mul(self.bytes_per_pixel()))
    }

    /// Expands one packed pixel to straight RGBA: Gray8 to opaque gray, Alpha8 to
    /// black with its coverage as alpha, and RGBA unchanged.
    ///
    /// Returns `None` if `pixel` is not exactly one pixel long.
    pub fn expand(self, pixel: &[u8]) -> Option<[u8; 4]> {
        match (self, pixel) {
            (Self::Gray8, &[gray]) => Some([gray, gray, gray, 255]),
            (Self::Alpha8, &[alpha]) => Some([0, 0, 0, alpha]),
            (Self::RGBA8888, &[r, g, b, a]) => Some([r, g, b, a]),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{LineCap, LineJoin, TextRenderingMode};
    use num_traits::FromPrimitive;

    #[test]
    fn line_cap_pdf_codes_round_trip() {
        for (variant, expected) in [
            (LineCap::Butt, 0),
            (LineCap::Round, 1),
            (LineCap::Square, 2),
        ] {
            assert_eq!(variant.as_pdf_code(), expected);
            assert_eq!(LineCap::from_u8(variant.as_pdf_code()), Some(variant));
        }
    }

    #[test]
    fn line_join_pdf_codes_round_trip() {
        for (variant, expected) in [
            (LineJoin::Miter, 0),
            (LineJoin::Round, 1),
            (LineJoin::Bevel, 2),
        ] {
            assert_eq!(variant.as_pdf_code(), expected);
            assert_eq!(LineJoin::from_u8(variant.as_pdf_code()), Some(variant));
        }
    }

    #[test]
    fn text_rendering_mode_pdf_codes_round_trip() {
        for (variant, expected) in [
            (TextRenderingMode::Fill, 0),
            (TextRenderingMode::Stroke, 1),
            (TextRenderingMode::FillAndStroke, 2),
            (TextRenderingMode::Invisible, 3),
            (TextRenderingMode::FillAndClip, 4),
            (TextRenderingMode::StrokeAndClip, 5),
            (TextRenderingMode::FillStrokeAndClip, 6),
            (TextRenderingMode::Clip, 7),
        ] {
            assert_eq!(variant.as_pdf_code(), expected);
            assert_eq!(
                TextRenderingMode::from_u8(variant.as_pdf_code()),
                Some(variant)
            );
        }
    }
}
