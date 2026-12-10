//! The pixel layouts decoded image samples come in.

use pdf_filter::image_payload::DctColor;
use pdf_graphics::color::Color;

use crate::error::PdfImageError;

/// The alpha of a fully opaque straight RGBA pixel.
const OPAQUE: u8 = u8::MAX;

/// How the bytes of decoded samples make up pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SampleFormat {
    /// One gray sample per pixel.
    Gray,
    /// Red, green and blue samples.
    Rgb,
    /// Cyan, magenta, yellow and black ink amounts.
    Cmyk,
    /// Render-ready straight RGBA.
    Rgba,
}

impl From<DctColor> for SampleFormat {
    fn from(color: DctColor) -> Self {
        match color {
            DctColor::Gray => Self::Gray,
            DctColor::Rgb => Self::Rgb,
            DctColor::Cmyk => Self::Cmyk,
        }
    }
}

impl SampleFormat {
    /// Returns the format of samples of a device color space with `components`
    /// components: gray, RGB or CMYK.
    pub(crate) fn of_device_components(components: usize) -> Result<Self, PdfImageError> {
        match components {
            1 => Ok(Self::Gray),
            3 => Ok(Self::Rgb),
            4 => Ok(Self::Cmyk),
            _ => Err(PdfImageError::InvalidColorComponentCount),
        }
    }

    /// Returns the bytes in one pixel.
    pub(crate) fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Gray => 1,
            Self::Rgb => 3,
            Self::Cmyk | Self::Rgba => 4,
        }
    }

    /// Converts up to `pixels` whole pixels of `samples` into straight RGBA, opaque
    /// unless the samples are RGBA already.
    pub(crate) fn to_rgba(self, samples: &[u8], pixels: usize) -> Vec<u8> {
        let pixels = samples
            .len()
            .checked_div(self.bytes_per_pixel())
            .unwrap_or(0)
            .min(pixels);
        let mut rgba = vec![0; pixels.saturating_mul(4)];
        let output = rgba.as_chunks_mut::<4>().0.iter_mut();
        match self {
            Self::Gray => {
                for (pixel, &gray) in output.zip(samples) {
                    *pixel = [gray, gray, gray, OPAQUE];
                }
            }
            Self::Rgb => {
                for (pixel, &[red, green, blue]) in output.zip(samples.as_chunks::<3>().0) {
                    *pixel = [red, green, blue, OPAQUE];
                }
            }
            Self::Cmyk => {
                for (pixel, cmyk) in output.zip(samples.as_chunks::<4>().0) {
                    let [c, m, y, k] = cmyk.map(|ink| f32::from(ink) / 255.0);
                    let [red, green, blue, _] = Color::from_cmyk(c, m, y, k).to_rgba8();
                    *pixel = [red, green, blue, OPAQUE];
                }
            }
            Self::Rgba => {
                for (pixel, source) in output.zip(samples.as_chunks::<4>().0) {
                    *pixel = *source;
                }
            }
        }
        rgba
    }
}
