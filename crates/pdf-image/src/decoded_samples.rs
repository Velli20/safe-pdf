use std::{borrow::Cow, sync::Arc};

use bytes::{Bytes, BytesMut};
use pdf_color_space::{color_space::ColorSpace, indexed_color_space::IndexedColorSpace};
use pdf_decode::{
    DecodeMap, DecodeRange, SampleLayout, decode_sample_bytes, expand_indexed_values,
};
use pdf_filter::image_payload::{DctColor, ImagePayload};

use pdf_graphics::{Image, PixelFormat};

use crate::error::PdfImageError;
use crate::image_metadata::ImageMetadata;
use crate::jpx_image::{JpxDisplay, JpxImage};
use crate::raster;
use crate::sample_format::SampleFormat;

/// Stores decoded sample bytes before the final pixel format conversion.
#[derive(Debug, Clone)]
pub(crate) struct DecodedSamples {
    /// How the bytes of `image_data` make up pixels.
    pub(crate) format: SampleFormat,
    pub(crate) image_data: Bytes,
}

impl DecodedSamples {
    /// Decodes an image stream's payload into samples for the display pipeline.
    pub(crate) fn decode(
        payload: ImagePayload,
        metadata: &ImageMetadata,
    ) -> Result<Self, PdfImageError> {
        let decoded_samples = match payload {
            ImagePayload::Jpx(codestream) => Self::decode_jpx(&codestream, metadata)?,
            ImagePayload::Samples(raw_data) => Self::decode_samples(raw_data, metadata)?,
            ImagePayload::Dct { samples, color } => Self::decode_dct(samples, color, metadata)?,
        };

        decoded_samples.validate(metadata)?;
        Ok(decoded_samples)
    }

    /// Decodes raw image bytes into component samples based on the configured color space.
    fn decode_samples(raw_data: Bytes, metadata: &ImageMetadata) -> Result<Self, PdfImageError> {
        match &metadata.color_space {
            Some(ColorSpace::Indexed(indexed)) => Self::decode_indexed(raw_data, metadata, indexed),
            Some(color_space) => match color_space.image_device_equivalent() {
                Some(device) => {
                    let format = SampleFormat::of_device_components(device.num_color_components())?;
                    Self::decode_direct(raw_data, metadata, format)
                }
                None => Self::decode_direct_rgba(raw_data, metadata, color_space),
            },
            None => Self::decode_direct(raw_data, metadata, SampleFormat::Gray),
        }
    }

    /// Decodes a JPEG 2000 codestream into display samples.
    ///
    /// The codestream supplies the component count, precision, and colour
    /// description, so neither `/BitsPerComponent` nor the flattened byte
    /// length is consulted. PDF ignores `/Decode` for a JPX image, and forbids
    /// `JPXDecode` on an image mask, so no decode array is applied here.
    fn decode_jpx(codestream: &[u8], metadata: &ImageMetadata) -> Result<Self, PdfImageError> {
        let JpxDisplay {
            color_space,
            components,
            color,
            alpha,
        } = JpxImage::decode(codestream)?.into_display(
            metadata.color_space.as_ref(),
            metadata.smask_in_data,
            metadata.size.width(),
            metadata.size.height(),
        )?;

        if alpha.is_none() && color_space.image_device_equivalent().is_some() {
            return Ok(Self {
                format: SampleFormat::of_device_components(components)?,
                image_data: color.into(),
            });
        }

        // PDF ignores `/Decode` for a JPX image.
        let image_data =
            SampleConversion::new(&color_space, None).to_rgba(&color, u8::MAX, alpha.as_deref())?;

        Ok(Self {
            format: SampleFormat::Rgba,
            image_data: image_data.into(),
        })
    }

    /// Ensures the decoded component stream is large enough for the declared dimensions.
    fn validate(&self, metadata: &ImageMetadata) -> Result<(), PdfImageError> {
        let expected_bytes = metadata
            .pixel_count()
            .saturating_mul(self.format.bytes_per_pixel());
        if self.image_data.len() < expected_bytes {
            return Err(PdfImageError::TruncatedImageData {
                expected_bytes,
                actual_bytes: self.image_data.len(),
            });
        }

        Ok(())
    }

    /// Decodes a `DCTDecode` filter's samples, which the JPEG decoder delivered as `color`.
    ///
    /// Samples with the color space's own component count hold that space's components
    /// as encoded, such as CMYK ink amounts or L*a*b* values. Unless the space draws its
    /// samples directly as gray or RGB, they take the regular path, which applies
    /// `/Decode` and the color space's conversion. Otherwise they are drawn in `color`,
    /// with `/Decode` applied when their component count matches the color space's,
    /// the count the decode map was built for.
    fn decode_dct(
        samples: Bytes,
        color: DctColor,
        metadata: &ImageMetadata,
    ) -> Result<Self, PdfImageError> {
        let matches_space = metadata
            .color_space
            .as_ref()
            .is_some_and(|color_space| color_space.num_color_components() == color.components());
        let drawn_as_samples = metadata.color_space.as_ref().is_none_or(|color_space| {
            matches!(
                color_space.image_device_equivalent(),
                Some(ColorSpace::DeviceGray | ColorSpace::DeviceRGB)
            )
        });
        if metadata.bits_per_component != 8 || (matches_space && !drawn_as_samples) {
            return Self::decode_samples(samples, metadata);
        }

        let format = SampleFormat::from(color);
        let samples: Bytes = match metadata.decode.as_ref().filter(|_| matches_space) {
            Some(decode) => decode.apply_to_bytes(&samples, u8::MAX, u8::MAX).into(),
            None => samples,
        };
        let pixels = metadata.pixel_count();
        // A JPEG of a single pixel stands for an image of one color.
        let image_data = if samples.len() == format.bytes_per_pixel() && pixels > 1 {
            samples.repeat(pixels).into()
        } else {
            zero_padded(samples, pixels.saturating_mul(format.bytes_per_pixel()))
        };
        Ok(Self { format, image_data })
    }

    /// Decodes indexed image samples, applies `/Decode`, and expands palette entries.
    fn decode_indexed(
        raw_data: Bytes,
        metadata: &ImageMetadata,
        indexed: &Arc<IndexedColorSpace>,
    ) -> Result<Self, PdfImageError> {
        let palette = Palette::new(indexed)?;
        let sample_codes = Self::decode_image_sample_codes(raw_data, 1, metadata)?;
        let indices = match metadata.decode.as_ref() {
            Some(decode) => decode
                .apply_to_indices(&sample_codes, metadata.sample_max())
                .into(),
            None => sample_codes,
        };
        let image_data = expand_indexed_values(
            &indices,
            &palette.entries,
            indexed.hival,
            palette.format.bytes_per_pixel(),
        )?;

        Ok(Self {
            format: palette.format,
            image_data: image_data.into(),
        })
    }

    /// Decodes non-indexed image samples and applies the `/Decode` transform.
    fn decode_direct(
        raw_data: Bytes,
        metadata: &ImageMetadata,
        format: SampleFormat,
    ) -> Result<Self, PdfImageError> {
        let sample_codes =
            Self::decode_image_sample_codes(raw_data, format.bytes_per_pixel(), metadata)?;

        Ok(Self {
            format,
            image_data: Self::apply_decode(
                sample_codes,
                metadata.decode.as_ref(),
                metadata.sample_max(),
                metadata.image_mask,
            ),
        })
    }

    /// Converts decoded samples through their declared non-device color space.
    fn decode_direct_rgba(
        raw_data: Bytes,
        metadata: &ImageMetadata,
        color_space: &ColorSpace,
    ) -> Result<Self, PdfImageError> {
        let components = color_space.num_color_components();
        let sample_codes = Self::decode_image_sample_codes(raw_data, components, metadata)?;
        let sample_max = metadata.sample_max();
        let image_data = SampleConversion::new(color_space, metadata.decode.as_ref()).to_rgba(
            &sample_codes,
            sample_max,
            None,
        )?;

        Ok(Self {
            format: SampleFormat::Rgba,
            image_data: image_data.into(),
        })
    }

    /// Maps samples to bytes through an explicit decode map or the implicit PDF
    /// identity default.
    ///
    /// An image mask paints where its decoded value is 0, so its samples are
    /// returned as coverage instead, the complement of the decoded value: 255
    /// where the mask paints.
    fn apply_decode(
        sample_codes: Bytes,
        decode: Option<&DecodeMap>,
        sample_max: u8,
        image_mask: bool,
    ) -> Bytes {
        let decode = match decode {
            Some(decode) => Cow::Borrowed(decode),
            None if sample_max == u8::MAX && !image_mask => return sample_codes,
            None => Cow::Owned(DecodeMap::from(DecodeRange::identity())),
        };
        let decode = match image_mask {
            true => Cow::Owned(decode.complemented()),
            false => decode,
        };
        // Freshly decoded samples are not shared, so this maps their buffer without a copy.
        let mut decoded = BytesMut::from(sample_codes);
        decode.apply_in_place(&mut decoded, sample_max, u8::MAX);
        decoded.freeze()
    }

    fn decode_image_sample_codes(
        raw_data: Bytes,
        samples_per_pixel: usize,
        metadata: &ImageMetadata,
    ) -> Result<Bytes, PdfImageError> {
        let layout = SampleLayout::RowAligned {
            width: metadata.size.width(),
            height: metadata.size.height(),
            samples_per_pixel,
        };
        let raw_data = zero_padded(raw_data, layout.byte_len(metadata.bits_per_component));
        let sample_codes =
            decode_sample_bytes(raw_data.as_ref(), metadata.bits_per_component, layout)?;

        Ok(match sample_codes {
            Cow::Borrowed(samples) => raw_data.slice(..samples.len()),
            Cow::Owned(samples) => samples.into(),
        })
    }
}

impl DecodedSamples {
    /// Builds the render-ready image of these samples, combined with `soft_mask`, which
    /// must have the image's size.
    pub(crate) fn into_image(self, soft_mask: Option<&Image>, metadata: &ImageMetadata) -> Image {
        let Some(mask) = soft_mask else {
            return self.into_unmasked_image(metadata);
        };
        let mut rgba = self.into_rgba_pixels(metadata);
        for ([_, _, _, alpha], coverage) in rgba
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(mask.rgba_pixels().map(raster::soft_mask_coverage))
        {
            *alpha = raster::multiply_alpha(*alpha, coverage);
        }
        metadata.image(rgba.into(), PixelFormat::RGBA8888)
    }

    /// Returns the samples as render-ready RGBA.
    pub(crate) fn into_rgba(self, metadata: &ImageMetadata) -> Self {
        Self {
            image_data: self.into_rgba_pixels(metadata).into(),
            format: SampleFormat::Rgba,
        }
    }

    /// Builds the image of these samples alone, keeping their buffer when it is
    /// render-ready as it is.
    fn into_unmasked_image(self, metadata: &ImageMetadata) -> Image {
        let rgba_len = metadata.pixel_count().saturating_mul(4);
        let pixel_format = match self.format {
            // An image mask's samples are coverage, painted later in the fill color.
            SampleFormat::Gray if metadata.image_mask => PixelFormat::Alpha8,
            SampleFormat::Gray => PixelFormat::Gray8,
            SampleFormat::Rgba if self.image_data.len() <= rgba_len => PixelFormat::RGBA8888,
            SampleFormat::Rgb | SampleFormat::Cmyk | SampleFormat::Rgba => {
                return metadata.image(
                    self.into_rgba_pixels(metadata).into(),
                    PixelFormat::RGBA8888,
                );
            }
        };
        metadata.image(self.image_data, pixel_format)
    }

    /// Converts the samples into straight RGBA pixels, no more than the image declares.
    fn into_rgba_pixels(self, metadata: &ImageMetadata) -> Vec<u8> {
        let pixels = metadata.pixel_count();
        match self.format {
            SampleFormat::Rgba => {
                // Freshly decoded samples are not shared, so this takes over their buffer
                // without a copy.
                let mut rgba = Vec::from(self.image_data);
                rgba.truncate(pixels.saturating_mul(4));
                rgba
            }
            format => format.to_rgba(&self.image_data, pixels),
        }
    }
}

/// Extends `data` with zeros to `len` bytes.
///
/// A filter that fails partway, or a stream cut short, still draws the rows it decoded;
/// the samples it lacks are zero. Data that is empty, or already long enough, is
/// returned as it is, so an image with no data at all stays unreadable.
fn zero_padded(data: Bytes, len: usize) -> Bytes {
    if data.is_empty() || data.len() >= len {
        return data;
    }
    let mut padded = BytesMut::from(data);
    padded.resize(len, 0);
    padded.freeze()
}

/// An Indexed space's palette, as the bytes each index expands to.
struct Palette<'a> {
    /// The entries, one pixel of `format` each, in index order.
    entries: Cow<'a, [u8]>,
    /// The format of each entry: the base's device components, or render-ready RGBA.
    format: SampleFormat,
}

impl<'a> Palette<'a> {
    /// Returns the palette of `indexed`.
    ///
    /// A device base's components are drawn as they are, so its lookup table serves
    /// directly. Any other base converts each entry to RGBA once, so no pixel goes
    /// through the color space.
    fn new(indexed: &'a Arc<IndexedColorSpace>) -> Result<Self, PdfImageError> {
        if let Some(base) = indexed.base.device_equivalent() {
            return Ok(Self {
                entries: Cow::Borrowed(&indexed.lookup),
                format: SampleFormat::of_device_components(base.num_color_components())?,
            });
        }
        let color_space = ColorSpace::Indexed(Arc::clone(indexed));
        let mut entries = Vec::with_capacity(
            usize::from(indexed.hival)
                .saturating_add(1)
                .saturating_mul(4),
        );
        for index in 0..=indexed.hival {
            entries.extend_from_slice(&color_space.apply(&[f32::from(index)])?.to_rgba8());
        }
        Ok(Self {
            entries: Cow::Owned(entries),
            format: SampleFormat::Rgba,
        })
    }
}

/// How a non-device color space reads one pixel's samples as color components.
enum ComponentDomain<'a> {
    /// An explicit `/Decode` array maps each sample into its component range.
    Decode(&'a DecodeMap),
    /// An Indexed space reads its component as a palette index rather than a
    /// fraction of full scale, so the sample passes through unnormalized.
    Index,
    /// `L*a*b*` samples span L* 0 to 100 and the space's `[amin amax bmin bmax]` ranges.
    Lab([f32; 4]),
    /// Samples are fractions of full scale.
    Fraction,
}

impl<'a> ComponentDomain<'a> {
    /// Selects the domain of `color_space`, or of `decode` when the image gives one.
    fn new(color_space: &ColorSpace, decode: Option<&'a DecodeMap>) -> Self {
        match (decode, color_space) {
            (Some(decode), _) => Self::Decode(decode),
            (None, ColorSpace::Indexed(_)) => Self::Index,
            (None, ColorSpace::Lab(lab)) => Self::Lab(lab.range),
            (None, _) => Self::Fraction,
        }
    }

    /// Writes the color components of one pixel's samples into `components`.
    fn read(&self, pixel: &[u8], sample_max: u8, components: &mut [f32]) {
        let fraction = |sample: u8| f32::from(sample) / f32::from(sample_max.max(1));
        match self {
            Self::Decode(decode) => decode.apply_to_f32(pixel, sample_max, components),
            Self::Lab([amin, amax, bmin, bmax]) => {
                if let ([l, a, b, ..], [cl, ca, cb, ..]) = (pixel, components) {
                    *cl = fraction(*l) * 100.0;
                    *ca = amin + fraction(*a) * (amax - amin);
                    *cb = bmin + fraction(*b) * (bmax - bmin);
                }
            }
            Self::Index => {
                for (sample, component) in pixel.iter().zip(components.iter_mut()) {
                    *component = f32::from(*sample);
                }
            }
            Self::Fraction => {
                for (sample, component) in pixel.iter().zip(components.iter_mut()) {
                    *component = fraction(*sample);
                }
            }
        }
    }
}

/// Converts the samples of a non-device color space into RGBA.
struct SampleConversion<'a> {
    /// The space the samples' components are colors of.
    color_space: &'a ColorSpace,
    /// How each pixel's samples are read as components of `color_space`.
    domain: ComponentDomain<'a>,
}

impl<'a> SampleConversion<'a> {
    /// Converts samples of `color_space`, read through `decode` when the image gives one.
    fn new(color_space: &'a ColorSpace, decode: Option<&'a DecodeMap>) -> Self {
        Self {
            color_space,
            domain: ComponentDomain::new(color_space, decode),
        }
    }

    /// Converts interleaved samples into RGBA, one pixel at a time, so no intermediate
    /// copy of the whole image is held in floating point.
    ///
    /// Opacity comes from `alpha`, one value per pixel, when it is given, and otherwise
    /// from the color the space produces.
    fn to_rgba(
        &self,
        samples: &[u8],
        sample_max: u8,
        alpha: Option<&[u8]>,
    ) -> Result<Vec<u8>, PdfImageError> {
        let components = self.color_space.num_color_components().max(1);
        let pixels = samples.len().checked_div(components).unwrap_or(0);
        let mut image_data = raster::pixel_buffer(pixels, 1, 4)?;
        let opacity = |index: usize, [red, green, blue, color_alpha]: [u8; 4]| {
            let opacity = alpha
                .and_then(|plane| plane.get(index).copied())
                .unwrap_or(color_alpha);
            [red, green, blue, opacity]
        };
        if components == 1 {
            // A single sample byte has at most 256 values, so each is converted once,
            // when it first appears.
            let mut colors = [None::<[u8; 4]>; 256];
            for (index, &sample) in samples.iter().enumerate() {
                let color = match colors.get_mut(usize::from(sample)) {
                    Some(Some(color)) => *color,
                    slot => {
                        let color = self.color(&[sample], sample_max, &mut [0.0])?;
                        if let Some(slot) = slot {
                            *slot = Some(color);
                        }
                        color
                    }
                };
                image_data.extend_from_slice(&opacity(index, color));
            }
            return Ok(image_data);
        }
        let mut pixel = vec![0.0; components];
        for (index, samples) in samples.chunks_exact(components).enumerate() {
            let color = self.color(samples, sample_max, &mut pixel)?;
            image_data.extend_from_slice(&opacity(index, color));
        }
        Ok(image_data)
    }

    /// Returns the RGBA color of one pixel's `samples`, reading them into `components`.
    fn color(
        &self,
        samples: &[u8],
        sample_max: u8,
        components: &mut [f32],
    ) -> Result<[u8; 4], PdfImageError> {
        self.domain.read(samples, sample_max, components);
        Ok(self.color_space.apply(components)?.to_rgba8())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use pdf_object_reader::{EmptySource, dictionary::Dictionary, object_variant::ObjectVariant};

    use super::*;

    #[test]
    fn apply_decode_preserves_shared_identity_samples() {
        let samples = Bytes::from_static(&[12, 34]);
        let decoded = DecodedSamples::apply_decode(samples.clone(), None, 255, false);

        assert_eq!(decoded.as_ptr(), samples.as_ptr());
    }

    /// Reads the metadata of an 8-bit DeviceGray image of `width` × `height` pixels.
    fn metadata(width: i64, height: i64) -> ImageMetadata {
        let dictionary = Dictionary::from_iter(BTreeMap::from([
            (Vec::from(b"BitsPerComponent"), ObjectVariant::Integer(8)),
            (
                Vec::from(b"ColorSpace"),
                pdf_object_reader::pdf_string::PdfString::from(
                    b"DeviceGray",
                    pdf_object_reader::string_kind::StringKind::Name,
                ),
            ),
            (Vec::from(b"Height"), ObjectVariant::Integer(height)),
            (Vec::from(b"Width"), ObjectVariant::Integer(width)),
        ]));
        pdf_object_reader::ObjectReader::new(EmptySource)
            .read::<ImageMetadata>(&ObjectVariant::Dictionary(dictionary))
            .expect("image metadata should be valid")
    }

    /// Builds the image of `data` in `format`, `width` × `height` pixels.
    fn image(
        data: Vec<u8>,
        format: SampleFormat,
        [width, height]: [i64; 2],
        soft_mask: Option<&Image>,
    ) -> Image {
        DecodedSamples {
            format,
            image_data: data.into(),
        }
        .into_image(soft_mask, &metadata(width, height))
    }

    /// A one-row gray soft mask of `coverage`.
    fn gray_mask(coverage: Vec<u8>) -> Image {
        Image {
            width: coverage.len(),
            height: 1,
            data: coverage.into(),
            pixel_format: PixelFormat::Gray8,
            interpolate: false,
        }
    }

    #[test]
    fn decode_direct_preserves_shared_identity_samples() {
        let samples = Bytes::from_static(&[12, 34]);

        let decoded =
            DecodedSamples::decode_direct(samples.clone(), &metadata(2, 1), SampleFormat::Gray)
                .expect("identity samples should decode");

        assert_eq!(decoded.image_data.as_ptr(), samples.as_ptr());
    }

    #[test]
    fn grayscale_without_soft_mask_reuses_samples() {
        let data = Bytes::from_static(&[12, 34]);
        let image = DecodedSamples {
            format: SampleFormat::Gray,
            image_data: data.clone(),
        }
        .into_image(None, &metadata(2, 1));

        assert_eq!(image.data.as_ptr(), data.as_ptr());
        assert_eq!(image.pixel_format, PixelFormat::Gray8);
    }

    #[test]
    fn rgb_samples_are_expanded_to_rgba() {
        let image = image(vec![10, 20, 30], SampleFormat::Rgb, [1, 1], None);

        assert_eq!(image.pixel_format, PixelFormat::RGBA8888);
        assert_eq!(image.data.as_ref(), &[10, 20, 30, 255]);
    }

    #[test]
    fn cmyk_samples_are_converted_to_rgba() {
        let image = image(vec![0, 0, 0, 0], SampleFormat::Cmyk, [1, 1], None);

        assert_eq!(image.data.as_ref(), &[255, 255, 255, 255]);
    }

    #[test]
    fn soft_mask_supplies_alpha_samples() {
        let mask = gray_mask(vec![0x10, 0xE0]);
        let image = image(vec![0x20, 0xC0], SampleFormat::Gray, [2, 1], Some(&mask));

        assert_eq!(
            image.data.as_ref(),
            &[0x20, 0x20, 0x20, 0x10, 0xC0, 0xC0, 0xC0, 0xE0]
        );
    }

    #[test]
    fn short_soft_mask_defaults_remaining_pixels_to_opaque() {
        let mask = gray_mask(vec![0x10]);
        let image = image(vec![0x20, 0xC0], SampleFormat::Gray, [2, 1], Some(&mask));

        assert_eq!(
            image.data.as_ref(),
            &[0x20, 0x20, 0x20, 0x10, 0xC0, 0xC0, 0xC0, 0xFF]
        );
    }

    #[test]
    fn incomplete_trailing_components_are_ignored() {
        let image = image(vec![10, 20, 30, 40, 50], SampleFormat::Rgb, [2, 1], None);

        assert_eq!(image.data.as_ref(), &[10, 20, 30, 255]);
    }

    #[test]
    fn conversion_stops_at_the_declared_pixel_count() {
        let image = image(
            vec![10, 20, 30, 40, 50, 60],
            SampleFormat::Rgb,
            [1, 1],
            None,
        );

        assert_eq!(image.data.as_ref(), &[10, 20, 30, 255]);
    }
}
