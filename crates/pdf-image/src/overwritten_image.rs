//! Images of which some pixels are overwritten.

use std::ops::Range;

use bytes::Bytes;
use num_traits::ToPrimitive;
use pdf_color_space::device_color::DeviceColor;
use pdf_filter::image_payload::{DctColor, ImagePayload};
use pdf_graphics::{Bounds, ConvexArea, point::Point, quad::Quad, rect::Rect};

use crate::{PdfImage, PdfImageError, decoded_samples::dct_pixels};

/// The samples of an image after some of its pixels were overwritten with zeros.
///
/// They are complete and hold nothing else: data after the last row is left out.
#[derive(Debug, Clone, PartialEq)]
pub struct OverwrittenImage {
    /// The size in pixels.
    pub size: Rect<usize>,
    /// The samples, without filters.
    pub samples: Bytes,
    /// The bits of each sample.
    pub bits_per_component: usize,
    /// The color the samples are in when it is not the color space of the image any more, so that
    /// its `/Decode` does not apply either.
    pub converted: Option<DeviceColor>,
    /// The opacity of each pixel in 8 bits, when the image data stated it.
    pub opacity: Option<Bytes>,
}

impl PdfImage {
    /// The size in pixels.
    #[must_use]
    pub fn size(&self) -> Rect<usize> {
        self.metadata.size
    }

    /// Decodes the image and overwrites every pixel that is even partly within `areas`, or next to
    /// one that is. The areas are in pixels, from the start of the first row.
    ///
    /// Samples of JPEG 2000 images are converted to RGB, and very large ones reduced.
    ///
    /// # Errors
    /// Fails when the image cannot be decoded, or its color space is not known.
    pub fn overwrite(&self, areas: &[ConvexArea]) -> Result<OverwrittenImage, PdfImageError> {
        let mut raster = SampleRaster::decode(self)?;
        for area in areas {
            raster.clear(area);
        }
        Ok(raster.into_image())
    }
}

/// Samples in rows that each start at a byte.
struct SampleRaster {
    /// The size in pixels.
    size: Rect<usize>,
    /// The rows.
    samples: Vec<u8>,
    /// The bits of each sample.
    bits_per_component: usize,
    /// The samples of each pixel.
    components: usize,
    /// The color the samples are in when it is not that of the image.
    converted: Option<DeviceColor>,
    /// The opacity of each pixel.
    opacity: Option<Vec<u8>>,
}

impl SampleRaster {
    /// Decodes the samples of `image`.
    fn decode(image: &PdfImage) -> Result<Self, PdfImageError> {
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
    fn pixel_bits(&self) -> usize {
        self.bits_per_component.saturating_mul(self.components)
    }

    /// The bytes of a row.
    fn row_length(&self) -> usize {
        let bits = self.size.width().saturating_mul(self.pixel_bits());
        bits.div_ceil(8)
    }

    /// Overwrites the pixels that `area` covers some of, and those next to them.
    fn clear(&mut self, area: &ConvexArea) {
        let Some(bounds) = area.bounds() else {
            return;
        };
        for row in widened(bounds.top, bounds.bottom, self.size.height()) {
            let Some(columns) = self.columns_of(area, &bounds, row) else {
                continue;
            };
            let bits = columns.start.saturating_mul(self.pixel_bits())
                ..columns.end.saturating_mul(self.pixel_bits());
            let length = self.row_length();
            let start = row.saturating_mul(length);
            if let Some(samples) = self.samples.get_mut(start..start.saturating_add(length)) {
                clear_bits(samples, bits);
            }
            let start = row.saturating_mul(self.size.width());
            let pixels = start.saturating_add(columns.start)..start.saturating_add(columns.end);
            if let Some(opacity) = &mut self.opacity
                && let Some(opacity) = opacity.get_mut(pixels)
            {
                opacity.fill(0);
            }
        }
    }

    /// The columns to overwrite in `row`.
    fn columns_of(&self, area: &ConvexArea, bounds: &Rect, row: usize) -> Option<Range<usize>> {
        let row = row.to_f32()?;
        let (left, right) = (bounds.left - 1.0, bounds.right + 1.0);
        let band = ConvexArea::new(&Quad {
            corners: [
                Point::new(left, row - 1.0),
                Point::new(right, row - 1.0),
                Point::new(right, row + 2.0),
                Point::new(left, row + 2.0),
            ],
        })?;
        let covered = band.clip(area.corners());
        let first = covered.iter().map(|point| point.x).reduce(f32::min)?;
        let last = covered.iter().map(|point| point.x).reduce(f32::max)?;
        Some(widened(first, last, self.size.width()))
    }

    /// The image with these samples.
    fn into_image(self) -> OverwrittenImage {
        OverwrittenImage {
            size: self.size,
            samples: self.samples.into(),
            bits_per_component: self.bits_per_component,
            converted: self.converted,
            opacity: self.opacity.map(Bytes::from),
        }
    }
}

/// The pixels of a side of `count` pixels that are between `first` and `last`, with one more at
/// each end.
fn widened(first: f32, last: f32, count: usize) -> Range<usize> {
    let start = (first.floor() - 1.0).max(0.0).to_usize().unwrap_or(count);
    let end = (last.ceil() + 1.0).max(0.0).to_usize().unwrap_or(count);
    start.min(count)..end.min(count)
}

/// Sets the bits `range` of `bytes` to zero, counted from the highest bit of the first byte.
fn clear_bits(bytes: &mut [u8], range: Range<usize>) {
    let mut bit = range.start;
    while bit < range.end {
        let index = bit / 8;
        let next = index.saturating_add(1).saturating_mul(8);
        let end = range.end.min(next);
        // The bits before the range, and those after it.
        let before = !u8::MAX.checked_shr(bits(bit % 8)).unwrap_or(0);
        let after = !u8::MAX
            .checked_shl(bits(next.saturating_sub(end)))
            .unwrap_or(0);
        if let Some(byte) = bytes.get_mut(index) {
            *byte &= before | after;
        }
        bit = end;
    }
}

/// `count`, which is at most 8, as the type that shifts take.
fn bits(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}
