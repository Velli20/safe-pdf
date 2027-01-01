//! Pages as pixels.

use thiserror::Error;

/// The pixels of a page that was drawn, by any renderer.
#[derive(Debug, Clone, Copy)]
pub struct PageImage<'a> {
    /// The number of pixels in a row.
    width: usize,
    /// The number of rows.
    height: usize,
    /// The pixels, row by row from the top.
    pixels: &'a [[u8; 4]],
}

/// The size of an image does not fit its pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("{bytes} bytes are not the RGBA pixels of a {width} x {height} image")]
pub struct ImageSizeError {
    /// The width in pixels.
    pub width: usize,
    /// The height in pixels.
    pub height: usize,
    /// The number of bytes given.
    pub bytes: usize,
}

impl<'a> PageImage<'a> {
    /// Wraps `rgba`, rows of unpremultiplied RGBA pixels from top to bottom.
    ///
    /// # Errors
    /// Fails unless there are four bytes for each pixel.
    pub fn new(width: usize, height: usize, rgba: &'a [u8]) -> Result<Self, ImageSizeError> {
        let (pixels, rest) = rgba.as_chunks();
        let is_complete = width.checked_mul(height) == Some(pixels.len()) && rest.is_empty();
        if !is_complete {
            return Err(ImageSizeError {
                width,
                height,
                bytes: rgba.len(),
            });
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    /// The number of pixels in a row.
    #[must_use]
    pub fn width(&self) -> usize {
        self.width
    }

    /// The number of rows.
    #[must_use]
    pub fn height(&self) -> usize {
        self.height
    }

    /// The pixels of the row `y`; none below the image.
    #[must_use]
    pub fn row(&self, y: usize) -> &'a [[u8; 4]] {
        let start = y.saturating_mul(self.width);
        let row = self.pixels.get(start..start.saturating_add(self.width));
        row.unwrap_or_default()
    }

    /// The red, green and blue of `pixel` in front of white.
    #[must_use]
    pub fn on_white(pixel: [u8; 4]) -> [u8; 3] {
        let [red, green, blue, alpha] = pixel;
        let color = [red, green, blue];
        if alpha == u8::MAX {
            return color;
        }
        color.map(|component| {
            let darkness = u16::from(u8::MAX.saturating_sub(component));
            let shown = darkness.saturating_mul(u16::from(alpha)) / 255;
            u8::MAX.saturating_sub(u8::try_from(shown).unwrap_or(u8::MAX))
        })
    }

    /// The color at `x` and `y`. Outside the image it is white.
    #[must_use]
    pub fn color(&self, x: usize, y: usize) -> [u8; 3] {
        let pixel = self.row(y).get(x).copied();
        pixel.map_or([u8::MAX; 3], Self::on_white)
    }
}
