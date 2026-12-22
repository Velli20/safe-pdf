//! Image XObject encoding for RGB, RGBA (with `/SMask`), Grayscale, and JPEG passthrough.

use bytes::Bytes;
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    stream::StreamObject,
};

use crate::error::WriteError;

/// Color space of a passthrough JPEG (`DCTDecode`) image stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JpegColorSpace {
    /// Single-channel grayscale (`DeviceGray`).
    DeviceGray,
    /// Three-channel RGB (`DeviceRGB`).
    DeviceRgb,
    /// Four-channel CMYK (`DeviceCMYK`).
    DeviceCmyk,
}

impl JpegColorSpace {
    /// Returns the PDF color space name bytes for this JPEG color space.
    #[must_use]
    pub const fn pdf_name(self) -> &'static [u8] {
        match self {
            Self::DeviceGray => b"DeviceGray",
            Self::DeviceRgb => b"DeviceRGB",
            Self::DeviceCmyk => b"DeviceCMYK",
        }
    }
}

/// Encoded image data ready to be written as a PDF Image XObject (and optional `/SMask`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedImage {
    width: u32,
    height: u32,
    bits_per_component: u8,
    color_space: &'static [u8],
    data: Vec<u8>,
    is_jpeg: bool,
    smask: Option<Vec<u8>>,
}

impl EncodedImage {
    /// Encodes an 8-bpc `DeviceRGB` image from packed RGB pixel bytes (`width * height * 3`).
    pub fn from_rgb(width: u32, height: u32, rgb: &[u8]) -> Result<Self, WriteError> {
        let expected = checked_pixel_len(width, height, 3)?;
        if rgb.len() != expected {
            return Err(WriteError::InvalidImageDataLength {
                expected,
                actual: rgb.len(),
            });
        }
        Ok(Self {
            width,
            height,
            bits_per_component: 8,
            color_space: b"DeviceRGB",
            data: rgb.to_vec(),
            is_jpeg: false,
            smask: None,
        })
    }

    /// Encodes an 8-bpc RGBA image (`width * height * 4`) by splitting it into a `DeviceRGB`
    /// image stream and a matching `DeviceGray` `/SMask` alpha stream.
    pub fn from_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Self, WriteError> {
        let expected = checked_pixel_len(width, height, 4)?;
        if rgba.len() != expected {
            return Err(WriteError::InvalidImageDataLength {
                expected,
                actual: rgba.len(),
            });
        }
        let pixel_count = checked_pixel_len(width, height, 1)?;
        let rgb_len = checked_pixel_len(width, height, 3)?;
        let mut rgb = Vec::with_capacity(rgb_len);
        let mut alpha = Vec::with_capacity(pixel_count);
        for &[r, g, b, a] in rgba.as_chunks::<4>().0 {
            rgb.push(r);
            rgb.push(g);
            rgb.push(b);
            alpha.push(a);
        }
        Ok(Self {
            width,
            height,
            bits_per_component: 8,
            color_space: b"DeviceRGB",
            data: rgb,
            is_jpeg: false,
            smask: Some(alpha),
        })
    }

    /// Encodes an 8-bpc `DeviceGray` image from packed grayscale pixel bytes (`width * height`).
    pub fn from_gray(width: u32, height: u32, gray: &[u8]) -> Result<Self, WriteError> {
        let expected = checked_pixel_len(width, height, 1)?;
        if gray.len() != expected {
            return Err(WriteError::InvalidImageDataLength {
                expected,
                actual: gray.len(),
            });
        }
        Ok(Self {
            width,
            height,
            bits_per_component: 8,
            color_space: b"DeviceGray",
            data: gray.to_vec(),
            is_jpeg: false,
            smask: None,
        })
    }

    /// Wraps raw JPEG bytes for passthrough embedding with `/Filter /DCTDecode`.
    ///
    /// The resulting [`StreamObject`] has `filters_applied = false` so the serializer
    /// writes the JPEG bytes unmodified.
    pub fn from_jpeg(
        width: u32,
        height: u32,
        color_space: JpegColorSpace,
        jpeg_bytes: Vec<u8>,
    ) -> Result<Self, WriteError> {
        validate_dimensions(width, height)?;
        if jpeg_bytes.is_empty() {
            return Err(WriteError::InvalidImageData(
                "JPEG image data must not be empty",
            ));
        }
        Ok(Self {
            width,
            height,
            bits_per_component: 8,
            color_space: color_space.pdf_name(),
            data: jpeg_bytes,
            is_jpeg: true,
            smask: None,
        })
    }

    /// Image width in pixels.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Image height in pixels.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Returns whether this image carries an alpha soft mask (`/SMask`).
    #[must_use]
    pub const fn has_smask(&self) -> bool {
        self.smask.is_some()
    }

    /// Builds the PDF Image XObject [`StreamObject`] and, when present, its `/SMask`
    /// [`StreamObject`].
    pub fn to_stream_objects(
        &self,
        image_id: ObjectId,
        smask_id: Option<ObjectId>,
    ) -> Result<(StreamObject, Option<StreamObject>), WriteError> {
        let mut dict = base_image_dictionary(
            self.width,
            self.height,
            self.bits_per_component,
            self.color_space,
        );

        let smask_stream = match (&self.smask, smask_id) {
            (Some(alpha), Some(mask_id)) => {
                dict.insert(b"SMask", ObjectVariant::Reference(mask_id));
                let mask_dict = base_image_dictionary(self.width, self.height, 8, b"DeviceGray");
                Some(StreamObject::new(
                    mask_id.number,
                    mask_id.generation,
                    mask_dict,
                    Bytes::copy_from_slice(alpha),
                ))
            }
            (Some(_), None) => {
                return Err(WriteError::InvalidStreamState(
                    "RGBA image requires an ObjectId for its /SMask stream".to_owned(),
                ));
            }
            (None, _) => None,
        };

        let image_stream = if self.is_jpeg {
            dict.insert(b"Filter", ObjectVariant::name_from_bytes(b"DCTDecode"));
            StreamObject::new_encoded(
                image_id.number,
                image_id.generation,
                dict,
                Bytes::copy_from_slice(&self.data),
            )
        } else {
            StreamObject::new(
                image_id.number,
                image_id.generation,
                dict,
                Bytes::copy_from_slice(&self.data),
            )
        };

        Ok((image_stream, smask_stream))
    }
}

fn validate_dimensions(width: u32, height: u32) -> Result<(), WriteError> {
    if width == 0 || height == 0 {
        return Err(WriteError::InvalidImageDimensions { width, height });
    }
    Ok(())
}

fn checked_pixel_len(width: u32, height: u32, channels: usize) -> Result<usize, WriteError> {
    validate_dimensions(width, height)?;
    let w = usize::try_from(width)
        .map_err(|_| WriteError::ValueOverflow("image width exceeds usize::MAX"))?;
    let h = usize::try_from(height)
        .map_err(|_| WriteError::ValueOverflow("image height exceeds usize::MAX"))?;
    w.checked_mul(h)
        .and_then(|pixels| pixels.checked_mul(channels))
        .ok_or(WriteError::ValueOverflow(
            "image pixel buffer length exceeds usize::MAX",
        ))
}

fn base_image_dictionary(
    width: u32,
    height: u32,
    bits_per_component: u8,
    color_space: &'static [u8],
) -> Dictionary {
    Dictionary::from_entries([
        (
            b"Type".as_slice(),
            ObjectVariant::name_from_bytes(b"XObject"),
        ),
        (
            b"Subtype".as_slice(),
            ObjectVariant::name_from_bytes(b"Image"),
        ),
        (
            b"Width".as_slice(),
            ObjectVariant::Integer(i64::from(width)),
        ),
        (
            b"Height".as_slice(),
            ObjectVariant::Integer(i64::from(height)),
        ),
        (
            b"ColorSpace".as_slice(),
            ObjectVariant::name_from_bytes(color_space),
        ),
        (
            b"BitsPerComponent".as_slice(),
            ObjectVariant::Integer(i64::from(bits_per_component)),
        ),
    ])
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn encodes_rgb_and_validates_length_and_dimensions() {
        let rgb = [255_u8, 0, 0, 0, 255, 0];
        let image = EncodedImage::from_rgb(2, 1, &rgb).unwrap();
        assert_eq!(image.width(), 2);
        assert_eq!(image.height(), 1);
        assert!(!image.has_smask());

        let (stream, smask) = image.to_stream_objects(ObjectId::new(1, 0), None).unwrap();
        assert!(smask.is_none());
        assert!(stream.filters_applied());
        assert_eq!(stream.raw_data(), &rgb);
        assert_eq!(
            stream.dictionary.get(b"ColorSpace"),
            Some(&ObjectVariant::name_from_bytes(b"DeviceRGB"))
        );

        assert!(matches!(
            EncodedImage::from_rgb(0, 2, &[]),
            Err(WriteError::InvalidImageDimensions {
                width: 0,
                height: 2
            })
        ));
        assert!(matches!(
            EncodedImage::from_rgb(2, 2, &rgb),
            Err(WriteError::InvalidImageDataLength {
                expected: 12,
                actual: 6
            })
        ));
    }

    #[test]
    fn encodes_rgba_into_rgb_and_gray8_smask() {
        let rgba = [10_u8, 20, 30, 128, 40, 50, 60, 255];
        let image = EncodedImage::from_rgba(2, 1, &rgba).unwrap();
        assert!(image.has_smask());

        let mask_id = ObjectId::new(2, 0);
        let (stream, smask) = image
            .to_stream_objects(ObjectId::new(1, 0), Some(mask_id))
            .unwrap();
        let smask = smask.expect("RGBA image must produce an SMask stream");
        assert_eq!(stream.raw_data(), &[10, 20, 30, 40, 50, 60]);
        assert_eq!(
            stream.dictionary.get(b"SMask"),
            Some(&ObjectVariant::Reference(mask_id))
        );
        assert_eq!(smask.raw_data(), &[128, 255]);
        assert_eq!(
            smask.dictionary.get(b"ColorSpace"),
            Some(&ObjectVariant::name_from_bytes(b"DeviceGray"))
        );
        assert_eq!(
            smask.dictionary.get(b"BitsPerComponent"),
            Some(&ObjectVariant::Integer(8))
        );
    }

    #[test]
    fn encodes_grayscale_and_rejects_overflow() {
        let gray = [0_u8, 64, 128, 255];
        let image = EncodedImage::from_gray(2, 2, &gray).unwrap();
        let (stream, smask) = image.to_stream_objects(ObjectId::new(3, 0), None).unwrap();
        assert!(smask.is_none());
        assert_eq!(stream.raw_data(), &gray);
        assert_eq!(
            stream.dictionary.get(b"ColorSpace"),
            Some(&ObjectVariant::name_from_bytes(b"DeviceGray"))
        );

        assert!(matches!(
            EncodedImage::from_rgb(u32::MAX, u32::MAX, &[]),
            Err(WriteError::ValueOverflow(_))
        ));
    }

    #[test]
    fn encodes_jpeg_passthrough_unmodified() {
        let fake_jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0xFF, 0xD9];
        let image =
            EncodedImage::from_jpeg(16, 8, JpegColorSpace::DeviceCmyk, fake_jpeg.clone()).unwrap();
        let (stream, smask) = image.to_stream_objects(ObjectId::new(4, 0), None).unwrap();
        assert!(smask.is_none());
        assert!(!stream.filters_applied());
        assert_eq!(stream.raw_data(), fake_jpeg.as_slice());
        assert_eq!(
            stream.dictionary.get(b"Filter"),
            Some(&ObjectVariant::name_from_bytes(b"DCTDecode"))
        );
        assert_eq!(
            stream.dictionary.get(b"ColorSpace"),
            Some(&ObjectVariant::name_from_bytes(b"DeviceCMYK"))
        );

        assert!(matches!(
            EncodedImage::from_jpeg(10, 10, JpegColorSpace::DeviceRgb, Vec::new()),
            Err(WriteError::InvalidImageData(_))
        ));
    }
}
