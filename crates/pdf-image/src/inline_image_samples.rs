//! Description of decoded inline images, for writing them again.

use bytes::Bytes;
use pdf_color_space::color_space::ColorSpace;
use pdf_filter::image_payload::{DctColor, ImagePayload};
use pdf_graphics::rect::Rect;
use pdf_object_reader::{
    dictionary::Dictionary, object_variant::ObjectVariant, pdf_string::PdfString,
    string_kind::StringKind,
};

use crate::{
    InlineImage, PdfImage, PdfImageError, color_key_mask::ColorKeyMask,
    decoded_samples::dct_pixels, image_metadata::ImageEntries,
};

/// An inline image as unfiltered samples, which draws like the image it was made from.
#[derive(Debug)]
pub struct InlineImageSamples {
    /// The image dictionary, with unabbreviated keys and without a `/Filter`.
    pub dictionary: Dictionary,
    /// The samples that the dictionary describes.
    pub samples: Bytes,
}

impl InlineImage {
    /// Describes the image by its samples, without the filters they were read through.
    ///
    /// # Errors
    ///
    /// Returns an error if the image's color space cannot be written in an inline image and
    /// its samples cannot be converted to one that can.
    pub fn to_samples(&self) -> Result<InlineImageSamples, PdfImageError> {
        match self {
            Self::Ready(image) => image.to_inline_samples(),
            Self::ResourceColorSpace {
                name,
                entries,
                payload,
            } => {
                let mut dictionary = entries.to_dictionary()?;
                let name = ObjectVariant::name_from_bytes(name.as_bytes());
                dictionary.insert(b"ColorSpace", name);
                Ok(InlineImageSamples {
                    dictionary,
                    samples: payload.shared_data(),
                })
            }
        }
    }
}

impl PdfImage {
    /// Describes the image by samples in its own color space where an inline image can name
    /// that, in the color its JPEG data was drawn in, or else in RGB.
    fn to_inline_samples(&self) -> Result<InlineImageSamples, PdfImageError> {
        let metadata = &self.metadata;
        let mut samples = self.payload.shared_data();
        let mut color_space = metadata.color_space.clone();
        let mut decode = metadata.decode.as_ref();
        if let ImagePayload::Dct { color, .. } = self.payload.decode()?
            && metadata.draws_in_dct_color(color)
        {
            samples = dct_pixels(samples, color, metadata.pixel_count());
            if !metadata.has_components_of(color) {
                // The ranges of a color key are those of the declared components.
                if metadata.color_key.is_some() {
                    return Err(PdfImageError::InlineColorKeyConversion);
                }
                color_space = Some(match color {
                    DctColor::Gray => ColorSpace::DeviceGray,
                    DctColor::Rgb => ColorSpace::DeviceRGB,
                    DctColor::Cmyk => ColorSpace::DeviceCMYK,
                });
                decode = None;
            }
        }
        let color_space = match color_space.as_ref().map(inline_color_space) {
            Some(None) => return self.to_inline_rgb(),
            color_space => color_space.flatten(),
        };

        let mut dictionary = image_dictionary(&metadata.size, metadata.interpolate)?;
        dictionary.insert(b"BitsPerComponent", integer(metadata.bits_per_component)?);
        if let Some(color_space) = color_space {
            dictionary.insert(b"ColorSpace", color_space);
        }
        let decode = decode.map(|decode| numbers(decode.values()));
        let color_key = metadata.color_key.as_ref();
        describe_meaning(&mut dictionary, metadata.image_mask, decode, color_key);
        Ok(InlineImageSamples {
            dictionary,
            samples,
        })
    }

    /// Describes the image by the pixels it draws.
    fn to_inline_rgb(&self) -> Result<InlineImageSamples, PdfImageError> {
        // Keyed pixels are transparent, which RGB samples cannot express.
        if self.metadata.color_key.is_some() {
            return Err(PdfImageError::InlineColorKeyConversion);
        }
        let image = self.decode(None)?;
        let size = Rect::<usize>::from_size(image.width, image.height);
        let mut dictionary = image_dictionary(&size, image.interpolate)?;
        dictionary.insert(b"BitsPerComponent", ObjectVariant::Integer(8));
        dictionary.insert(b"ColorSpace", ObjectVariant::name_from_bytes(b"DeviceRGB"));
        let samples: Vec<u8> = image
            .rgba_pixels()
            .flat_map(|[red, green, blue, _]| [red, green, blue])
            .collect();
        Ok(InlineImageSamples {
            dictionary,
            samples: samples.into(),
        })
    }
}

impl ImageEntries {
    /// Returns the dictionary with these entries, except for `/Filter`.
    fn to_dictionary(&self) -> Result<Dictionary, PdfImageError> {
        let mut dictionary = image_dictionary(&self.size, self.interpolate)?;
        if let Some(bits_per_component) = self.bits_per_component {
            dictionary.insert(b"BitsPerComponent", integer(bits_per_component)?);
        }
        let decode = self.decode.as_ref();
        let decode = decode.map(|decode| numbers(decode.iter().copied()));
        let color_key = self.color_key.as_ref();
        describe_meaning(&mut dictionary, self.image_mask, decode, color_key);
        Ok(dictionary)
    }
}

/// Returns the dictionary of an image of `size`, without what its samples mean.
fn image_dictionary(size: &Rect<usize>, interpolate: bool) -> Result<Dictionary, PdfImageError> {
    let mut dictionary = Dictionary::default();
    dictionary.insert(b"Width", integer(size.width())?);
    dictionary.insert(b"Height", integer(size.height())?);
    if interpolate {
        dictionary.insert(b"Interpolate", ObjectVariant::Boolean(true));
    }
    Ok(dictionary)
}

/// Adds the entries that state how samples are painted, apart from their color space.
fn describe_meaning(
    dictionary: &mut Dictionary,
    image_mask: bool,
    decode: Option<ObjectVariant>,
    color_key: Option<&ColorKeyMask>,
) {
    if image_mask {
        dictionary.insert(b"ImageMask", ObjectVariant::Boolean(true));
    }
    if let Some(decode) = decode {
        dictionary.insert(b"Decode", decode);
    }
    if let Some(color_key) = color_key {
        dictionary.insert(b"Mask", numbers(color_key.values()));
    }
}

/// Returns the object that names a color space drawing image samples like `color_space` in
/// an inline image, which allows only device spaces and palettes of their colors.
fn inline_color_space(color_space: &ColorSpace) -> Option<ObjectVariant> {
    let ColorSpace::Indexed(indexed) = color_space else {
        return device_name(&color_space.image_device_equivalent()?);
    };
    let entries = vec![
        ObjectVariant::name_from_bytes(b"Indexed"),
        device_name(&indexed.base.device_equivalent()?)?,
        ObjectVariant::Integer(i64::from(indexed.hival)),
        PdfString::from(indexed.lookup.as_ref(), StringKind::Hexadecimal),
    ];
    Some(ObjectVariant::Array(entries.into()))
}

/// Returns the name of a device color space.
fn device_name(color_space: &ColorSpace) -> Option<ObjectVariant> {
    let name: &[u8] = match color_space {
        ColorSpace::DeviceGray => b"DeviceGray",
        ColorSpace::DeviceRGB => b"DeviceRGB",
        ColorSpace::DeviceCMYK => b"DeviceCMYK",
        _ => return None,
    };
    Some(ObjectVariant::name_from_bytes(name))
}

/// Returns a count as an object.
fn integer(value: usize) -> Result<ObjectVariant, PdfImageError> {
    i64::try_from(value)
        .map(ObjectVariant::Integer)
        .map_err(|_| PdfImageError::InvalidImageData(format!("{value} is too large to write")))
}

/// Returns an array of numbers.
fn numbers(values: impl Iterator<Item = f32>) -> ObjectVariant {
    let values: Vec<ObjectVariant> = values
        .map(|value| ObjectVariant::Real(f64::from(value)))
        .collect();
    ObjectVariant::Array(values.into())
}
