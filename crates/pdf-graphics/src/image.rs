use bytes::Bytes;
use num_traits::ToPrimitive;

use crate::{PixelFormat, Size, color::Color, rect::Rect, transform::Transform};

/// Reasons a render-ready image is malformed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ImageError {
    /// The width or height is zero.
    #[error("image has empty dimensions")]
    EmptyDimensions,
    /// The packed byte count of the dimensions overflows `usize`.
    #[error("image byte count overflows")]
    SizeOverflow,
    /// The pixel data is not exactly as long as the dimensions declare.
    #[error("image has {actual} bytes of pixel data, expected {expected}")]
    ByteLength {
        /// Bytes the dimensions and pixel format require.
        expected: usize,
        /// Bytes present.
        actual: usize,
    },
}

/// Represents render-ready raster image pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    /// Shared pixel data.
    pub data: Bytes,
    /// The width of the image in pixels.
    pub width: usize,
    /// The height of the image in pixels.
    pub height: usize,
    /// The pixel format of the image data.
    pub pixel_format: PixelFormat,
    /// Whether the PDF asks for the image to be smoothed when it is enlarged (`/Interpolate`).
    pub interpolate: bool,
}

impl Image {
    /// Checks that the image has nonempty dimensions and exactly the packed byte
    /// length they declare.
    ///
    /// Unlike decoded PDF samples, render-ready buffers must not contain trailing bytes.
    ///
    /// # Errors
    ///
    /// Returns an [`ImageError`] describing the first check that fails.
    pub fn validate(&self) -> Result<(), ImageError> {
        if self.width == 0 || self.height == 0 {
            return Err(ImageError::EmptyDimensions);
        }
        let expected = self
            .pixel_format
            .byte_len(self.width, self.height)
            .ok_or(ImageError::SizeOverflow)?;
        if self.data.len() != expected {
            return Err(ImageError::ByteLength {
                expected,
                actual: self.data.len(),
            });
        }
        Ok(())
    }

    /// Iterates complete pixels as straight RGBA, see [`PixelFormat::expand`].
    ///
    /// This iterator borrows the buffer without validating declared dimensions.
    /// Decoder soft masks intentionally accept short buffers and ignore incomplete
    /// trailing RGBA pixels; callers needing exact buffers call [`Self::validate`] first.
    pub fn rgba_pixels(&self) -> impl Iterator<Item = [u8; 4]> + '_ {
        let format = self.pixel_format;
        self.data
            .chunks_exact(format.bytes_per_pixel())
            .filter_map(move |pixel| format.expand(pixel))
    }

    /// Reads the pixel at `index` as straight RGBA, see [`PixelFormat::expand`].
    ///
    /// A pixel beyond the end of the buffer reads as zero.
    pub fn pixel(&self, index: usize) -> [u8; 4] {
        let format = self.pixel_format;
        let start = index.saturating_mul(format.bytes_per_pixel());
        self.data
            .get(start..start.saturating_add(format.bytes_per_pixel()))
            .and_then(|pixel| format.expand(pixel))
            .unwrap_or([0; 4])
    }

    /// Reads the pixel containing `(x, y)` in source-pixel coordinates as straight RGBA.
    ///
    /// Returns `None` outside the image's half-open bounds.
    pub fn nearest_pixel(&self, x: f32, y: f32) -> Option<[u8; 4]> {
        let column = x.floor().to_usize().filter(|column| *column < self.width)?;
        let row = y.floor().to_usize().filter(|row| *row < self.height)?;
        Some(self.pixel(row.checked_mul(self.width)?.checked_add(column)?))
    }

    /// Returns the image dimensions.
    ///
    /// The method converts the declared width and height into the `u32`
    /// coordinate range expected by browser canvas APIs. It is a portable
    /// capability on the image model; callers still perform buffer and storage
    /// validation separately where that crate-specific context is needed.
    pub fn dimensions(&self) -> Option<[u32; 2]> {
        let width = u32::try_from(self.width).ok()?;
        let height = u32::try_from(self.height).ok()?;
        Some([width, height])
    }

    /// Smallest ratio of device area to source area at which an image drawn without
    /// `/Interpolate` stops being smoothed; milder enlargements are still smoothed.
    const PIXEL_REPLICATION_AREA_RATIO: f32 = 8.0;

    /// Returns whether drawing through `unit_to_device` enlarges the image so much,
    /// without `/Interpolate`, that each source pixel is replicated rather than smoothed.
    ///
    /// `unit_to_device` maps the image's unit square to device pixels. Replication needs
    /// both axes to grow and the device area to reach
    /// [`Self::PIXEL_REPLICATION_AREA_RATIO`] times the source area; otherwise the image
    /// is smoothed, and an axis that shrinks averages the source pixels it covers.
    pub fn replicates_pixels(&self, unit_to_device: &Transform) -> bool {
        if self.interpolate {
            return false;
        }
        // A side longer than `u16::MAX` can never be outgrown on a device, so it maps to
        // infinity and the image is smoothed.
        let source_len = |len: usize| u16::try_from(len).map_or(f32::INFINITY, f32::from);
        let (source_width, source_height) = (source_len(self.width), source_len(self.height));
        let Size {
            width: device_width,
            height: device_height,
        } = unit_to_device.axis_scales();
        device_width >= source_width
            && device_height >= source_height
            && device_width * device_height
                >= Self::PIXEL_REPLICATION_AREA_RATIO * source_width * source_height
    }

    /// Returns `unit_to_device` adjusted so the image covers whole device pixels, when the
    /// image is axis-aligned and less than one device pixel wide or tall; otherwise `None`.
    ///
    /// The device rectangle is rounded outward to pixel edges, as PDFium places images, so
    /// a thin image such as a 1×1 mask stretched into a rule still paints at least one row
    /// or column instead of falling between pixel centres. The image's orientation is kept.
    /// A degenerate placement, with a side of zero length, is left alone.
    pub fn sub_pixel_placement(unit_to_device: &Transform) -> Option<Transform> {
        let Transform { sx, kx, ky, sy, .. } = *unit_to_device;
        let axis_aligned = (kx == 0.0 && ky == 0.0) || (sx == 0.0 && sy == 0.0);
        if !axis_aligned || unit_to_device.validate().is_err() {
            return None;
        }
        let bounds = unit_to_device.map_rect(&Rect::new(1.0, 1.0));
        let (width, height) = (bounds.width(), bounds.height());
        let thin = width < 1.0 || height < 1.0;
        if !thin || width <= 0.0 || height <= 0.0 || !width.is_finite() || !height.is_finite() {
            return None;
        }
        let outer = Rect {
            left: bounds.left.floor(),
            top: bounds.top.floor(),
            right: bounds.right.ceil(),
            bottom: bounds.bottom.ceil(),
        };
        let (scale_x, scale_y) = (outer.width() / width, outer.height() / height);
        // Maps `bounds` onto `outer`; it is applied after `unit_to_device`.
        let fit = Transform::from_row(
            scale_x,
            0.0,
            0.0,
            scale_y,
            outer.left - bounds.left * scale_x,
            outer.top - bounds.top * scale_y,
        );
        Some(fit.post_concatenated(unit_to_device))
    }

    /// Creates a render-ready image from decoded component samples.
    ///
    /// Single-component images without a soft mask retain their grayscale
    /// buffer. All other images are converted to RGBA pixels.
    pub fn from_decoded_samples(
        data: Bytes,
        width: usize,
        height: usize,
        num_color_components: usize,
        soft_mask: Option<&Self>,
        interpolate: bool,
    ) -> Self {
        let convert_to_rgba = soft_mask.is_some() || num_color_components != 1;
        if !convert_to_rgba {
            return Self {
                data,
                width,
                height,
                pixel_format: PixelFormat::Gray8,
                interpolate,
            };
        }

        Self {
            data: Bytes::from(Self::to_rgba(
                data.as_ref(),
                width,
                height,
                num_color_components,
                soft_mask,
            )),
            width,
            height,
            pixel_format: PixelFormat::RGBA8888,
            interpolate,
        }
    }

    /// Converts decoded image samples into RGBA pixels with an optional soft-mask alpha channel.
    fn to_rgba(
        image_data: &[u8],
        width: usize,
        height: usize,
        num_color_components: usize,
        soft_mask: Option<&Self>,
    ) -> Vec<u8> {
        match num_color_components {
            0 => Vec::new(),
            1 => Self::convert_pixels(
                image_data,
                width,
                height,
                num_color_components,
                soft_mask,
                Self::append_gray_rgba,
            ),
            3 => Self::convert_pixels(
                image_data,
                width,
                height,
                num_color_components,
                soft_mask,
                Self::append_rgb_rgba,
            ),
            4 => Self::convert_pixels(
                image_data,
                width,
                height,
                num_color_components,
                soft_mask,
                Self::append_cmyk_rgba,
            ),
            _ => Self::convert_pixels(
                image_data,
                width,
                height,
                num_color_components,
                soft_mask,
                Self::append_fallback_rgba,
            ),
        }
    }

    /// Converts component chunks with a format-specific pixel writer.
    #[inline]
    fn convert_pixels(
        image_data: &[u8],
        width: usize,
        height: usize,
        num_color_components: usize,
        soft_mask: Option<&Self>,
        mut write_pixel: impl FnMut(&mut [u8], &[u8], u8),
    ) -> Vec<u8> {
        let declared_pixels = width.saturating_mul(height);
        let available_pixels = image_data
            .len()
            .checked_div(num_color_components)
            .unwrap_or(0);
        let num_pixels = declared_pixels.min(available_pixels);
        let mut out = vec![0; num_pixels.saturating_mul(4)];
        let mut pixels = out
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(image_data.chunks_exact(num_color_components));

        if let Some(mask) = soft_mask {
            for (alpha, (out_pixel, components)) in mask.data.iter().copied().zip(pixels.by_ref()) {
                write_pixel(out_pixel, components, alpha);
            }
        }

        for (out_pixel, components) in pixels {
            write_pixel(out_pixel, components, 255);
        }

        out
    }

    /// Appends a grayscale sample as an RGBA pixel.
    #[inline]
    fn append_gray_rgba(out: &mut [u8], components: &[u8], alpha: u8) {
        let &[gray] = components else {
            return;
        };
        let [r, g, b, a] = out else {
            return;
        };
        *r = gray;
        *g = gray;
        *b = gray;
        *a = alpha;
    }

    /// Appends an RGB sample as an RGBA pixel.
    #[inline]
    fn append_rgb_rgba(out: &mut [u8], rgb: &[u8], alpha: u8) {
        let &[r, g, b] = rgb else {
            return;
        };
        let [out_r, out_g, out_b, out_a] = out else {
            return;
        };
        *out_r = r;
        *out_g = g;
        *out_b = b;
        *out_a = alpha;
    }

    /// Appends a CMYK sample converted to RGBA.
    #[inline]
    fn append_cmyk_rgba(out: &mut [u8], cmyk: &[u8], alpha: u8) {
        let &[c, m, y, k] = cmyk else {
            return;
        };
        let [r, g, b, a] = out else {
            return;
        };
        let [c, m, y, k] = [c, m, y, k].map(|component| f32::from(component) / 255.0);
        [*r, *g, *b, _] = Color::from_cmyk(c, m, y, k).to_rgba8();
        *a = alpha;
    }

    /// Appends a best-effort RGBA pixel for unsupported component counts.
    #[inline]
    fn append_fallback_rgba(out: &mut [u8], components: &[u8], alpha: u8) {
        let [r, g, b, a] = out else {
            return;
        };
        for (channel, component) in [r, g, b].into_iter().zip(components) {
            *channel = *component;
        }
        *a = alpha;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::Image;
    use crate::{PixelFormat, rect::Rect, transform::Transform};
    use bytes::Bytes;

    /// Asserts that `a` and `b` agree to within rounding error.
    fn assert_close(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-4, "{a} != {b}");
    }

    #[test]
    /// A 1×1 image stretched into a rule thinner than a pixel covers the whole pixel rows
    /// it touches and keeps its vertical flip (pdf.js issue4436).
    fn sub_pixel_rule_covers_whole_pixels() {
        let placement = Transform::from_row(270.0, 0.0, 0.0, -0.72, 15.0, 38.22);
        let snapped = Image::sub_pixel_placement(&placement).unwrap();
        let bounds = snapped.map_rect(&Rect::new(1.0, 1.0));
        assert_close(bounds.left, 15.0);
        assert_close(bounds.right, 285.0);
        assert_close(bounds.top, 37.0);
        assert_close(bounds.bottom, 39.0);
        // The unit square's origin still maps to the bottom edge.
        let (_, origin_y) = snapped.transform_point(0.0, 0.0);
        assert_close(origin_y, 39.0);
    }

    #[test]
    /// An image at least a pixel wide and tall keeps its exact placement.
    fn pixel_sized_image_is_not_snapped() {
        let placement = Transform::from_row(2.5, 0.0, 0.0, 1.5, 0.3, 0.7);
        assert_eq!(Image::sub_pixel_placement(&placement), None);
    }

    #[test]
    /// A rotated or sheared image is not snapped, nor is one of zero thickness.
    fn rotated_and_degenerate_images_are_not_snapped() {
        let sheared = Transform::from_row(100.0, 0.2, 0.1, 0.5, 0.0, 0.0);
        assert_eq!(Image::sub_pixel_placement(&sheared), None);
        let flat = Transform::from_row(100.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        assert_eq!(Image::sub_pixel_placement(&flat), None);
    }

    #[test]
    /// A thin image keeps its horizontal mirroring and quarter turn when snapped.
    fn snapping_keeps_orientation() {
        let mirrored = Transform::from_row(-10.0, 0.0, 0.0, 0.4, 20.0, 5.2);
        let snapped = Image::sub_pixel_placement(&mirrored).unwrap();
        let (x0, _) = snapped.transform_point(0.0, 0.0);
        let (x1, _) = snapped.transform_point(1.0, 0.0);
        assert_close(x0, 20.0);
        assert_close(x1, 10.0);
        assert_close(snapped.map_rect(&Rect::new(1.0, 1.0)).height(), 1.0);

        // Unit x runs down the device, unit y runs right, 0.3 px wide.
        let turned = Transform::from_row(0.0, 10.0, 0.3, 0.0, 4.6, 2.0);
        let snapped = Image::sub_pixel_placement(&turned).unwrap();
        let bounds = snapped.map_rect(&Rect::new(1.0, 1.0));
        assert_close(bounds.left, 4.0);
        assert_close(bounds.right, 5.0);
        let (_, y1) = snapped.transform_point(1.0, 0.0);
        assert_close(y1, 12.0);
    }

    #[test]
    fn clone_shares_pixel_data() {
        let data = Bytes::from_static(&[1, 2, 3, 4]);
        let image = Image {
            data: data.clone(),
            width: 1,
            height: 1,
            pixel_format: PixelFormat::RGBA8888,
            interpolate: false,
        };

        assert_eq!(image.clone().data.as_ptr(), data.as_ptr());
    }

    #[test]
    fn grayscale_without_soft_mask_reuses_samples() {
        let data = Bytes::from_static(&[12, 34]);
        let image = Image::from_decoded_samples(data.clone(), 2, 1, 1, None, false);

        assert_eq!(image.data.as_ptr(), data.as_ptr());
        assert_eq!(image.pixel_format, PixelFormat::Gray8);
    }

    #[test]
    fn rgb_samples_are_expanded_to_rgba() {
        let image = Image::from_decoded_samples(vec![10, 20, 30].into(), 1, 1, 3, None, false);

        assert_eq!(image.pixel_format, PixelFormat::RGBA8888);
        assert_eq!(image.data.as_ref(), &[10, 20, 30, 255]);
    }

    #[test]
    fn cmyk_samples_are_converted_to_rgba() {
        let image = Image::from_decoded_samples(vec![0, 0, 0, 0].into(), 1, 1, 4, None, false);

        assert_eq!(image.data.as_ref(), &[255, 255, 255, 255]);
    }

    #[test]
    fn uncommon_component_counts_use_available_color_channels() {
        let image = Image::from_decoded_samples(vec![10, 20].into(), 1, 1, 2, None, false);

        assert_eq!(image.data.as_ref(), &[10, 20, 0, 255]);
    }

    #[test]
    fn soft_mask_supplies_alpha_samples() {
        let soft_mask = Image {
            data: vec![0x10, 0xE0].into(),
            width: 2,
            height: 1,
            pixel_format: PixelFormat::Gray8,
            interpolate: false,
        };
        let image =
            Image::from_decoded_samples(vec![0x20, 0xC0].into(), 2, 1, 1, Some(&soft_mask), false);

        assert_eq!(
            image.data.as_ref(),
            &[0x20, 0x20, 0x20, 0x10, 0xC0, 0xC0, 0xC0, 0xE0]
        );
    }

    #[test]
    fn short_soft_mask_defaults_remaining_pixels_to_opaque() {
        let soft_mask = Image {
            data: vec![0x10].into(),
            width: 1,
            height: 1,
            pixel_format: PixelFormat::Gray8,
            interpolate: false,
        };
        let image =
            Image::from_decoded_samples(vec![0x20, 0xC0].into(), 2, 1, 1, Some(&soft_mask), false);

        assert_eq!(
            image.data.as_ref(),
            &[0x20, 0x20, 0x20, 0x10, 0xC0, 0xC0, 0xC0, 0xFF]
        );
    }

    #[test]
    fn zero_components_produce_an_empty_rgba_image() {
        let image = Image::from_decoded_samples(vec![10, 20].into(), 1, 1, 0, None, false);

        assert_eq!(image.pixel_format, PixelFormat::RGBA8888);
        assert!(image.data.is_empty());
    }

    #[test]
    fn incomplete_trailing_components_are_ignored() {
        let image =
            Image::from_decoded_samples(vec![10, 20, 30, 40, 50].into(), 2, 1, 3, None, false);

        assert_eq!(image.data.as_ref(), &[10, 20, 30, 255]);
    }

    #[test]
    fn conversion_stops_at_the_declared_pixel_count() {
        let image =
            Image::from_decoded_samples(vec![10, 20, 30, 40, 50, 60].into(), 1, 1, 3, None, false);

        assert_eq!(image.data.as_ref(), &[10, 20, 30, 255]);
    }
}
