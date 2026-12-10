use std::{borrow::Cow, sync::Arc};

use bytes::{Bytes, BytesMut};
use pdf_color_space::{color_space::ColorSpace, indexed_color_space::IndexedColorSpace};
use pdf_decode::{
    DecodeMap, DecodeRange, SampleLayout, decode_sample_bytes, expand_indexed_values,
};
use pdf_filter::image_payload::ImagePayload;

use crate::error::PdfImageError;
use crate::image_metadata::ImageMetadata;
use crate::jpx_image::{JpxDisplay, JpxImage};
use crate::raster;

/// Stores decoded sample bytes before the final pixel format conversion.
#[derive(Debug, Clone)]
pub(crate) struct DecodedSamples {
    pub(crate) num_color_components: usize,
    pub(crate) image_data: Bytes,
    /// Whether `image_data` is already render-ready RGBA rather than source components.
    pub(crate) is_rgba: bool,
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
        };

        decoded_samples.validate(metadata)?;
        Ok(decoded_samples)
    }

    /// Decodes raw image bytes into component samples based on the configured color space.
    fn decode_samples(raw_data: Bytes, metadata: &ImageMetadata) -> Result<Self, PdfImageError> {
        if let Some(decoded_samples) = Self::decode_preconverted_dct(&raw_data, metadata) {
            return Ok(decoded_samples);
        }

        match &metadata.color_space {
            Some(ColorSpace::Indexed(indexed)) => match indexed.base.device_equivalent() {
                Some(base) => Self::decode_indexed(
                    raw_data,
                    metadata,
                    base.num_color_components(),
                    indexed.hival,
                    &indexed.lookup,
                ),
                None => Self::decode_indexed_rgba(raw_data, metadata, indexed),
            },
            // A CalRGB image draws its samples as RGB; the calibration applies only to
            // colors painted in the space.
            Some(cal_rgb @ ColorSpace::CalRGB(_)) => {
                Self::decode_direct(raw_data, metadata, cal_rgb.num_color_components())
            }
            Some(color_space) => match color_space.device_equivalent() {
                Some(device) => {
                    Self::decode_direct(raw_data, metadata, device.num_color_components())
                }
                None => Self::decode_direct_rgba(raw_data, metadata, color_space),
            },
            None => Self::decode_direct(raw_data, metadata, 1),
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

        if alpha.is_none() && color_space.device_equivalent().is_some() {
            return Ok(Self {
                num_color_components: components,
                image_data: color.into(),
                is_rgba: false,
            });
        }

        // PDF ignores `/Decode` for a JPX image.
        let image_data =
            SampleConversion::new(&color_space, None).to_rgba(&color, u8::MAX, alpha.as_deref())?;

        Ok(Self {
            num_color_components: 4,
            image_data: image_data.into(),
            is_rgba: true,
        })
    }

    /// Ensures the decoded component stream is large enough for the declared dimensions.
    fn validate(&self, metadata: &ImageMetadata) -> Result<(), PdfImageError> {
        if self.num_color_components == 0 {
            return Err(PdfImageError::InvalidColorComponentCount);
        }

        let expected_bytes = metadata
            .pixel_count()
            .saturating_mul(self.num_color_components);
        if self.image_data.len() < expected_bytes {
            return Err(PdfImageError::TruncatedImageData {
                expected_bytes,
                actual_bytes: self.image_data.len(),
            });
        }

        Ok(())
    }

    /// Uses DCT decoder output as display samples when the JPEG decoder already converted color.
    ///
    /// Output with the color space's own component count holds that space's components
    /// as encoded, such as CMYK ink amounts or L*a*b* values. Unless the space draws its
    /// samples directly as gray or RGB, it is left to the regular path, which applies
    /// `/Decode` and the color space's conversion. `/Decode` applies to the converted
    /// samples when their component count matches the color space's, the count the
    /// decode map was built for.
    fn decode_preconverted_dct(raw_data: &Bytes, metadata: &ImageMetadata) -> Option<Self> {
        let has_dct_filter = metadata
            .filters
            .as_ref()
            .is_some_and(|filters| filters.has_dct_filter());
        if metadata.bits_per_component != 8 || !has_dct_filter {
            return None;
        }

        let num_pixels = metadata.pixel_count();
        let num_color_components = Self::decoded_dct_component_count(raw_data.as_ref(), num_pixels)
            .or_else(|| Self::decoded_single_pixel_component_count(raw_data.as_ref()))?;
        let source_components = metadata
            .color_space
            .as_ref()
            .map(|color_space| color_space.num_color_components());
        let drawn_as_samples = metadata.color_space.as_ref().is_none_or(|color_space| {
            matches!(
                color_space.device_equivalent(),
                Some(ColorSpace::DeviceGray | ColorSpace::DeviceRGB)
            )
        });
        if source_components == Some(num_color_components) && !drawn_as_samples {
            return None;
        }

        let samples: Bytes = match metadata
            .decode
            .as_ref()
            .filter(|_| source_components == Some(num_color_components))
        {
            Some(decode) => decode.apply_to_bytes(raw_data, u8::MAX, u8::MAX).into(),
            None => raw_data.clone(),
        };
        let image_data = if samples.len() == num_color_components && num_pixels > 1 {
            samples.repeat(num_pixels).into()
        } else {
            samples
        };

        Some(Self {
            num_color_components,
            image_data,
            is_rgba: false,
        })
    }

    fn decoded_dct_component_count(raw_data: &[u8], num_pixels: usize) -> Option<usize> {
        [1, 3, 4]
            .into_iter()
            .find(|components| raw_data.len() == num_pixels.saturating_mul(*components))
    }

    fn decoded_single_pixel_component_count(raw_data: &[u8]) -> Option<usize> {
        [1, 3, 4]
            .into_iter()
            .find(|components| raw_data.len() == *components)
    }

    /// Decodes indexed image samples, applies `/Decode`, and expands palette entries.
    fn decode_indexed(
        raw_data: Bytes,
        metadata: &ImageMetadata,
        base_color_components: usize,
        hival: u8,
        lookup: &Bytes,
    ) -> Result<Self, PdfImageError> {
        let sample_codes = Self::decode_image_sample_codes(raw_data, 1, metadata)?;
        let sample_max = metadata.sample_max();
        let decoded_indices = match metadata.decode.as_ref() {
            Some(decode) => decode.apply_to_indices(&sample_codes, sample_max).into(),
            None => sample_codes,
        };

        let image_data = expand_indexed_values(
            decoded_indices.as_ref(),
            lookup,
            hival,
            base_color_components,
        )?;

        Ok(Self {
            num_color_components: base_color_components,
            image_data: image_data.into(),
            is_rgba: false,
        })
    }

    /// Converts an Indexed palette through a non-device base once, then maps pixels to RGBA.
    fn decode_indexed_rgba(
        raw_data: Bytes,
        metadata: &ImageMetadata,
        indexed: &Arc<IndexedColorSpace>,
    ) -> Result<Self, PdfImageError> {
        let sample_codes = Self::decode_image_sample_codes(raw_data, 1, metadata)?;
        let sample_max = metadata.sample_max();
        let indices = match metadata.decode.as_ref() {
            Some(decode) => decode.apply_to_indices(&sample_codes, sample_max).into(),
            None => sample_codes,
        };

        let indexed_color_space = ColorSpace::Indexed(Arc::clone(indexed));
        let mut palette = Vec::with_capacity(usize::from(indexed.hival).saturating_add(1));
        for index in 0..=indexed.hival {
            palette.push(indexed_color_space.apply(&[f32::from(index)])?.to_rgba8());
        }

        let mut image_data = Vec::with_capacity(indices.len().saturating_mul(4));
        for index in indices.iter().copied() {
            let bounded = index.min(indexed.hival);
            let rgba = palette.get(usize::from(bounded)).ok_or_else(|| {
                PdfImageError::InvalidImageData(format!(
                    "Indexed RGBA palette entry {bounded} is unavailable"
                ))
            })?;
            image_data.extend_from_slice(rgba);
        }

        Ok(Self {
            num_color_components: 4,
            image_data: image_data.into(),
            is_rgba: true,
        })
    }

    /// Decodes non-indexed image samples and applies the `/Decode` transform.
    fn decode_direct(
        raw_data: Bytes,
        metadata: &ImageMetadata,
        num_color_components: usize,
    ) -> Result<Self, PdfImageError> {
        let sample_codes =
            Self::decode_image_sample_codes(raw_data, num_color_components, metadata)?;
        let sample_max = metadata.sample_max();

        Ok(Self {
            num_color_components,
            image_data: Self::apply_decode(
                sample_codes,
                metadata.decode.as_ref(),
                sample_max,
                metadata.image_mask,
            ),
            is_rgba: false,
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
            num_color_components: 4,
            image_data: image_data.into(),
            is_rgba: true,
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
        decode
            .apply_to_bytes(sample_codes.as_ref(), sample_max, u8::MAX)
            .into()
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
        // A filter that fails partway, or a stream cut short, still draws the rows it
        // decoded; the samples it lacks are zero. An image with no data at all stays
        // unreadable.
        let expected_bytes = layout.byte_len(metadata.bits_per_component);
        let raw_data = if !raw_data.is_empty() && raw_data.len() < expected_bytes {
            let mut padded = BytesMut::from(raw_data);
            padded.resize(expected_bytes, 0);
            padded.freeze()
        } else {
            raw_data
        };
        let sample_codes =
            decode_sample_bytes(raw_data.as_ref(), metadata.bits_per_component, layout)?;

        Ok(match sample_codes {
            Cow::Borrowed(samples) => raw_data.slice(..samples.len()),
            Cow::Owned(samples) => samples.into(),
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
        let mut pixel = vec![0.0; components];
        for (index, samples) in samples.chunks_exact(components).enumerate() {
            self.domain.read(samples, sample_max, &mut pixel);
            let [red, green, blue, color_alpha] = self.color_space.apply(&pixel)?.to_rgba8();
            let opacity = alpha
                .and_then(|plane| plane.get(index).copied())
                .unwrap_or(color_alpha);
            image_data.extend_from_slice(&[red, green, blue, opacity]);
        }
        Ok(image_data)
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

    #[test]
    fn decode_direct_preserves_shared_identity_samples() {
        let dictionary = Dictionary::from_iter(BTreeMap::from([
            (Vec::from(b"BitsPerComponent"), ObjectVariant::Integer(8)),
            (
                Vec::from(b"ColorSpace"),
                pdf_object_reader::pdf_string::PdfString::from(
                    b"DeviceGray",
                    pdf_object_reader::string_kind::StringKind::Name,
                ),
            ),
            (Vec::from(b"Height"), ObjectVariant::Integer(1)),
            (Vec::from(b"Width"), ObjectVariant::Integer(2)),
        ]));
        let metadata = pdf_object_reader::ObjectReader::new(EmptySource)
            .read::<ImageMetadata>(&ObjectVariant::Dictionary(dictionary))
            .expect("direct image metadata should be valid");
        let samples = Bytes::from_static(&[12, 34]);

        let decoded = DecodedSamples::decode_direct(samples.clone(), &metadata, 1)
            .expect("identity samples should decode");

        assert_eq!(decoded.image_data.as_ptr(), samples.as_ptr());
    }
}
