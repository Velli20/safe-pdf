//! Samples of whole images, as they are stored.

use pdf_color_space::device_color::DeviceColor;
use pdf_filter::image_payload::{DctColor, ImagePayload};
use pdf_graphics::rect::Rect;

use crate::{PdfImage, PdfImageError, decoded_samples::dct_pixels};

/// Samples in rows that each start at a byte.
pub(crate) struct SampleRaster {
    /// The size in pixels.
    pub(crate) size: Rect<usize>,
    /// The rows.
    pub(crate) samples: Vec<u8>,
    /// The bits of each sample.
    pub(crate) bits_per_component: usize,
    /// The samples of each pixel.
    pub(crate) components: usize,
    /// The color the samples are in when it is not that of the image.
    pub(crate) converted: Option<DeviceColor>,
    /// The opacity of each pixel.
    pub(crate) opacity: Option<Vec<u8>>,
}

impl SampleRaster {
    /// Decodes the samples of `image`.
    pub(crate) fn decode(image: &PdfImage) -> Result<Self, PdfImageError> {
        let metadata = &image.metadata;
        let declared = match &metadata.color_space {
            Some(color_space) => Some(color_space.num_color_components()),
            None => metadata.image_mask.then_some(1),
        };
        let raster = match image.payload.decode()? {
            ImagePayload::Jpx(_) => return Self::of_display(image),
            ImagePayload::Samples(samples) => Self {
                size: metadata.size,
                samples: samples.into(),
                bits_per_component: metadata.bits_per_component,
                components: declared.ok_or(PdfImageError::InvalidColorComponentCount)?,
                converted: None,
                opacity: None,
            },
            ImagePayload::Dct { samples, color } => Self {
                size: metadata.size,
                samples: dct_pixels(samples, color, metadata.pixel_count()).into(),
                bits_per_component: 8,
                components: color.components(),
                converted: (declared != Some(color.components())).then_some(match color {
                    DctColor::Gray => DeviceColor::Gray,
                    DctColor::Rgb => DeviceColor::Rgb,
                    DctColor::Cmyk => DeviceColor::Cmyk,
                }),
                opacity: None,
            },
        };
        raster.complete()
    }

    /// The pixels that `image` shows, for data that describes its own colors.
    fn of_display(image: &PdfImage) -> Result<Self, PdfImageError> {
        let shown = image.decode(None)?;
        let pixels = shown.width.saturating_mul(shown.height);
        let mut samples = Vec::with_capacity(pixels.saturating_mul(3));
        let mut opacity = Vec::with_capacity(pixels);
        for [red, green, blue, alpha] in shown.rgba_pixels() {
            samples.extend([red, green, blue]);
            opacity.push(alpha);
        }
        let is_opaque = opacity.iter().all(|alpha| *alpha == u8::MAX);
        Self {
            size: Rect::<usize>::from_size(shown.width, shown.height),
            samples,
            bits_per_component: 8,
            components: 3,
            converted: Some(DeviceColor::Rgb),
            opacity: (!is_opaque).then_some(opacity),
        }
        .complete()
    }

    /// Gives the samples exactly the length that the size asks for.
    fn complete(mut self) -> Result<Self, PdfImageError> {
        if self.samples.is_empty() {
            return Err(PdfImageError::TruncatedImageData {
                expected_bytes: self.size.height().saturating_mul(self.row_length()),
                actual_bytes: 0,
            });
        }
        let length = self.size.height().saturating_mul(self.row_length());
        self.samples.resize(length, 0);
        Ok(self)
    }

    /// The bits of a pixel.
    pub(crate) fn pixel_bits(&self) -> usize {
        self.bits_per_component.saturating_mul(self.components)
    }

    /// The bytes of a row.
    pub(crate) fn row_length(&self) -> usize {
        let bits = self.size.width().saturating_mul(self.pixel_bits());
        bits.div_ceil(8)
    }
}
