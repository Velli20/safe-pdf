use std::{borrow::Cow, sync::Arc};

use bytes::Bytes;
use pdf_color_space::{color_space::ColorSpace, device_color::DeviceColor};
use pdf_filter::{
    filter::{Filter, Filters},
    image_payload::{EncodedPayload, ImagePayload},
    jpeg_frame::JpegFrameHeader,
};
use pdf_graphics::rect::Rect;
use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ObjectReadError, ReadResult,
    dictionary::Dictionary, object_variant::ObjectVariant, pdf_name::PdfName, stream::StreamObject,
};
use pdf_parser::inline_image::InlineImageDataEnd;

use crate::{
    error::PdfImageError,
    image_metadata::{ImageEntries, ImageMetadata},
};

/// An image stream's metadata and payload, ready to decode into a raster.
///
/// Image XObjects are read from their stream and keep their payload encoded until
/// [`PdfImage::decode`]; inline images are read from their dictionary and data and
/// decoded at once, see [`PdfImage::inline`].
#[derive(Debug, Clone)]
pub struct PdfImage {
    pub(crate) metadata: ImageMetadata,
    pub(crate) payload: EncodedPayload,
}

impl FromPdfObject for PdfImage {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        Ok(Self {
            metadata: context.reborrow().decode()?,
            payload: context.decode()?,
        })
    }
}

impl PdfImage {
    /// Reads an inline image from its header and encoded payload bytes.
    ///
    /// The filters are applied here, with the content stream holding the image, so a
    /// malformed image is rejected while that stream is read rather than when it is drawn.
    ///
    /// ISO 32000 restricts inline images to the filters that need no out-of-band
    /// metadata; JPXDecode is not among them. The filter chain stops at JPXDecode,
    /// so such an image is rejected without decoding its codestream.
    pub fn inline(
        header: impl Into<InlineImageHeader>,
        data: impl Into<Bytes>,
        access: &mut (impl ObjectAccess + ?Sized),
    ) -> Result<InlineImage, PdfImageError> {
        let header = header.into();
        let color_space = header.color_space.clone();
        let stream = header.into_stream(data);
        let payload = match access.read::<EncodedPayload>(&stream)?.decode()? {
            ImagePayload::Jpx(_) => return Err(PdfImageError::InlineJpxFilter),
            samples @ (ImagePayload::Samples(_) | ImagePayload::Dct { .. }) => {
                EncodedPayload::from(samples)
            }
        };
        Ok(match color_space {
            Some(name) => InlineImage::ResourceColorSpace {
                name,
                entries: access.read(&stream)?,
                payload,
            },
            None => InlineImage::Ready(Self {
                metadata: access.read(&stream)?,
                payload,
            }),
        })
    }

    /// Returns whether a failed read leaves the image without samples to draw: its
    /// dimensions are missing or invalid, or its filter chain failed.
    pub fn is_unreadable(error: &ObjectReadError) -> bool {
        let ObjectReadError::Decode { source, .. } = error else {
            return false;
        };
        source.is::<pdf_filter::error::FilterError>()
            || matches!(
                source.downcast_ref::<PdfImageError>(),
                Some(PdfImageError::InvalidImageDimensions { .. })
            )
    }

    /// Returns whether the image is a stencil mask (`/ImageMask true`), whose samples
    /// decode to coverage rather than color.
    pub fn is_image_mask(&self) -> bool {
        self.metadata.image_mask
    }

    /// Returns shared ownership of the payload bytes: filtered for an inline image,
    /// still encoded for an image XObject.
    pub fn shared_data(&self) -> Bytes {
        self.payload.shared_data()
    }

    /// Returns the JPEG file the image is stored as, if showing that file gives the image that
    /// [`Self::decode`] does without a soft mask. That is not so when the image dictionary changes
    /// its colors, or when they are CMYK.
    pub fn jpeg_file(&self) -> Option<Bytes> {
        let metadata = &self.metadata;
        if metadata.decode.is_some() || metadata.color_key.is_some() {
            return None;
        }
        let components = match metadata.color_space.as_ref()?.image_device_equivalent()? {
            ColorSpace::DeviceGray => 1,
            ColorSpace::DeviceRGB => 3,
            _ => return None,
        };
        let file = self.payload.jpeg_file()?;
        let frame = JpegFrameHeader::find(file)?;
        let size = [usize::from(frame.width), usize::from(frame.height)];
        let is_as_declared = frame.components == components
            && frame.precision == 8
            && size == [metadata.size.width(), metadata.size.height()];
        is_as_declared.then(|| file.clone())
    }
}

/// An image drawn from a content stream's `BI` operator.
#[derive(Debug, Clone)]
pub enum InlineImage {
    /// An image whose header defines its color space, or that needs none.
    Ready(PdfImage),
    /// An image whose `/ColorSpace` names an entry of the `/ColorSpace` resources it is
    /// drawn with (ISO 32000 §8.9.7), so its metadata is completed when it is drawn.
    ResourceColorSpace {
        /// The resource name of the color space.
        name: PdfName,
        /// The image's other entries.
        entries: ImageEntries,
        /// The filtered samples.
        payload: EncodedPayload,
    },
}

impl InlineImage {
    /// Returns the image to draw, looking up a color space resource by name with
    /// `color_space`; `None` when the image names a color space that is not found.
    ///
    /// # Errors
    ///
    /// Returns an error if the image's entries do not fit the resolved color space.
    pub fn resolve(
        &self,
        color_space: impl FnOnce(&[u8]) -> Option<ColorSpace>,
    ) -> Result<Option<Cow<'_, PdfImage>>, PdfImageError> {
        match self {
            Self::Ready(image) => Ok(Some(Cow::Borrowed(image))),
            Self::ResourceColorSpace {
                name,
                entries,
                payload,
            } => {
                let Some(resolved) = color_space(name.as_bytes()) else {
                    return Ok(None);
                };
                Ok(Some(Cow::Owned(PdfImage {
                    metadata: ImageMetadata::new(entries.clone(), Some(resolved))?,
                    payload: payload.clone(),
                })))
            }
        }
    }

    /// Returns the device color space its samples are given in, directly or through a palette.
    ///
    /// There is none for a stencil mask, nor for an image that names a color space resource.
    pub fn device_color(&self) -> Option<DeviceColor> {
        match self {
            Self::Ready(image) => image
                .metadata
                .color_space
                .as_ref()
                .and_then(ColorSpace::underlying_device_color),
            Self::ResourceColorSpace { .. } => None,
        }
    }

    /// Returns the bounds of the pixels.
    pub fn size(&self) -> Rect<usize> {
        match self {
            Self::Ready(image) => image.size(),
            Self::ResourceColorSpace { entries, .. } => entries.size,
        }
    }

    /// Returns whether it is smoothed when it is enlarged (`/Interpolate true`).
    pub fn is_interpolated(&self) -> bool {
        match self {
            Self::Ready(image) => image.metadata.interpolate,
            Self::ResourceColorSpace { entries, .. } => entries.interpolate,
        }
    }

    /// The name of the color space resource it is drawn with, if it names one.
    pub fn resource_color_space_mut(&mut self) -> Option<&mut PdfName> {
        match self {
            Self::Ready(_) => None,
            Self::ResourceColorSpace { name, .. } => Some(name),
        }
    }

    /// Returns shared ownership of the filtered samples.
    pub fn shared_data(&self) -> Bytes {
        match self {
            Self::Ready(image) => image.shared_data(),
            Self::ResourceColorSpace { payload, .. } => payload.shared_data(),
        }
    }
}

/// An inline image's dictionary with its abbreviated keys and colour-space names
/// expanded, read before the image data that follows it.
///
/// A `/ColorSpace` name other than a device colour space names a colour space resource;
/// it is taken out of the dictionary and kept apart until the image is drawn.
#[derive(Debug)]
pub struct InlineImageHeader {
    /// The expanded dictionary, without a `/ColorSpace` that names a resource.
    dictionary: ObjectVariant,
    /// The resource name of the image's color space.
    color_space: Option<PdfName>,
}

impl From<Dictionary> for InlineImageHeader {
    fn from(dictionary: Dictionary) -> Self {
        let mut dictionary = normalize_inline_image_dictionary(dictionary);
        let color_space = match dictionary.get(b"ColorSpace") {
            Some(ObjectVariant::String(name))
                if name.kind() == pdf_object_reader::string_kind::StringKind::Name
                    && DeviceColor::from_name(name.as_bytes()).is_none() =>
            {
                Some(PdfName::from(name.as_bytes()))
            }
            _ => None,
        };
        if color_space.is_some() {
            dictionary.take(b"ColorSpace");
        }
        Self {
            dictionary: ObjectVariant::Dictionary(dictionary),
            color_space,
        }
    }
}

impl InlineImageHeader {
    /// Returns the expanded dictionary as an object, for reading [`InlineDataEnd`].
    pub fn object(&self) -> &ObjectVariant {
        &self.dictionary
    }

    /// Combines the dictionary with the image's encoded data.
    fn into_stream(self, data: impl Into<Bytes>) -> ObjectVariant {
        let dictionary = match self.dictionary {
            ObjectVariant::Dictionary(dictionary) => dictionary,
            // Unreachable: a header is only built from a dictionary.
            _ => Dictionary::default(),
        };
        ObjectVariant::Stream(StreamObject::new_encoded(0, 0, dictionary, data))
    }
}

/// Where an inline image's data ends, as far as its header determines it: the byte
/// length of an unfiltered image whose dimensions, depth, and component count are known,
/// or the end-of-data marker of an ASCII first filter.
///
/// It is a hint for finding the end of the data, so unreadable entries make it unknown
/// rather than failing the read.
pub struct InlineDataEnd(pub InlineImageDataEnd);

impl FromPdfObject for InlineDataEnd {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut context = context.dictionary()?;
        if context.contains(Filters::KEY) {
            let first = context.lenient::<Filters>(Filters::KEY);
            return Ok(Self(
                match first
                    .as_ref()
                    .and_then(|filters| filters.into_iter().next())
                {
                    Some(Filter::ASCII85Decode) => InlineImageDataEnd::Marker(b"~>"),
                    Some(Filter::ASCIIHexDecode) => InlineImageDataEnd::Marker(b">"),
                    _ => InlineImageDataEnd::Unknown,
                },
            ));
        }
        let components = match context.lenient(b"ImageMask").unwrap_or(false) {
            true => Some(1),
            false => match context.lenient::<Arc<[u8]>>(b"ColorSpace").as_deref() {
                Some(b"Indexed") => Some(1),
                name => name
                    .and_then(DeviceColor::from_name)
                    .map(|color| usize::from(color.component_count())),
            },
        };
        let length = (|| {
            let width: usize = context.lenient(b"Width")?;
            let height: usize = context.lenient(b"Height")?;
            let bits_per_component: usize = context.lenient(b"BitsPerComponent")?;
            let bits_per_row = width
                .checked_mul(components?)?
                .checked_mul(bits_per_component)?;
            height.checked_mul(bits_per_row.div_ceil(8))
        })();
        Ok(Self(length.map_or(
            InlineImageDataEnd::Unknown,
            InlineImageDataEnd::Length,
        )))
    }
}

/// Expands an inline-image dictionary's abbreviated keys to their image XObject names.
///
/// The parser preserves the abbreviated inline-image keys from the content stream. Where
/// both spellings of a key are present, the abbreviation wins.
fn normalize_inline_image_dictionary(dictionary: Dictionary) -> Dictionary {
    let mut normalized = Dictionary::default();
    normalized.object_number = dictionary.object_number;

    // Entries arrive in key order, where each abbreviation sorts before its full name.
    for (key, value) in dictionary {
        let canonical_key = match key.as_bytes() {
            b"W" => PdfName::from(b"Width"),
            b"H" => PdfName::from(b"Height"),
            b"BPC" => PdfName::from(b"BitsPerComponent"),
            b"CS" => PdfName::from(b"ColorSpace"),
            b"IM" => PdfName::from(b"ImageMask"),
            b"I" => PdfName::from(b"Interpolate"),
            b"F" => PdfName::from(b"Filter"),
            b"D" => PdfName::from(b"Decode"),
            b"DP" => PdfName::from(b"DecodeParms"),
            _ => key,
        };
        if normalized.get(canonical_key.as_bytes()).is_some() {
            continue;
        }

        let canonical_value = match canonical_key.as_bytes() {
            b"ColorSpace" => normalize_inline_color_space(value),
            _ => value,
        };
        normalized.insert(canonical_key, canonical_value);
    }

    normalized
}

/// Expands abbreviated device colour-space names, including inside an array.
fn normalize_inline_color_space(value: ObjectVariant) -> ObjectVariant {
    match value {
        ObjectVariant::String(name)
            if name.kind() == pdf_object_reader::string_kind::StringKind::Name =>
        {
            let full_name = match name.as_bytes() {
                b"G" => DeviceColor::Gray.name(),
                b"RGB" => DeviceColor::Rgb.name(),
                b"CMYK" => DeviceColor::Cmyk.name(),
                b"I" => b"Indexed",
                _ => return ObjectVariant::String(name),
            };
            ObjectVariant::name_from_bytes(full_name)
        }
        ObjectVariant::Array(values) => ObjectVariant::Array(
            values
                .iter()
                .cloned()
                .map(normalize_inline_color_space)
                .collect(),
        ),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use bytes::Bytes;
    use pdf_object_reader::{EmptySource, dictionary::Dictionary, object_variant::ObjectVariant};

    use super::{PdfImage, normalize_inline_image_dictionary};

    #[test]
    fn normalize_inline_image_dictionary_expands_abbreviations() {
        let dictionary = pdf_object_reader::dictionary::Dictionary::from_iter(BTreeMap::from([
            (Vec::from(b"BPC"), ObjectVariant::Integer(8)),
            (
                Vec::from(b"CS"),
                pdf_object_reader::pdf_string::PdfString::from(
                    b"RGB",
                    pdf_object_reader::string_kind::StringKind::Name,
                ),
            ),
            (Vec::from(b"D"), ObjectVariant::Null),
            (Vec::from(b"DP"), ObjectVariant::Boolean(true)),
            (
                Vec::from(b"F"),
                pdf_object_reader::pdf_string::PdfString::from(
                    b"DCTDecode",
                    pdf_object_reader::string_kind::StringKind::Name,
                ),
            ),
            (Vec::from(b"H"), ObjectVariant::Integer(2)),
            (Vec::from(b"I"), ObjectVariant::Boolean(false)),
            (Vec::from(b"IM"), ObjectVariant::Boolean(true)),
            (Vec::from(b"W"), ObjectVariant::Integer(1)),
        ]));

        let normalized = normalize_inline_image_dictionary(dictionary);

        assert_eq!(
            normalized,
            Dictionary::from_iter(BTreeMap::from([
                (b"BitsPerComponent".to_vec(), ObjectVariant::Integer(8)),
                (
                    b"ColorSpace".to_vec(),
                    pdf_object_reader::pdf_string::PdfString::from(
                        b"DeviceRGB",
                        pdf_object_reader::string_kind::StringKind::Name
                    )
                ),
                (b"Decode".to_vec(), ObjectVariant::Null),
                (b"DecodeParms".to_vec(), ObjectVariant::Boolean(true)),
                (
                    b"Filter".to_vec(),
                    pdf_object_reader::pdf_string::PdfString::from(
                        b"DCTDecode",
                        pdf_object_reader::string_kind::StringKind::Name
                    )
                ),
                (b"Height".to_vec(), ObjectVariant::Integer(2)),
                (b"ImageMask".to_vec(), ObjectVariant::Boolean(true)),
                (b"Interpolate".to_vec(), ObjectVariant::Boolean(false)),
                (b"Width".to_vec(), ObjectVariant::Integer(1)),
            ]))
        );
    }

    #[test]
    fn normalize_inline_image_dictionary_expands_color_space_values() {
        let cases = [
            ("G", "DeviceGray"),
            ("RGB", "DeviceRGB"),
            ("CMYK", "DeviceCMYK"),
            ("I", "Indexed"),
        ];

        for (abbreviated, canonical) in cases {
            let dictionary =
                pdf_object_reader::dictionary::Dictionary::from_iter(BTreeMap::from([(
                    Vec::from(b"CS"),
                    pdf_object_reader::pdf_string::PdfString::from(
                        abbreviated.as_bytes(),
                        pdf_object_reader::string_kind::StringKind::Name,
                    ),
                )]));

            let normalized = normalize_inline_image_dictionary(dictionary);

            assert_eq!(
                normalized.get(b"ColorSpace".as_slice()),
                Some(&pdf_object_reader::pdf_string::PdfString::from(
                    canonical.as_bytes(),
                    pdf_object_reader::string_kind::StringKind::Name
                ))
            );
        }
    }

    #[test]
    fn normalize_inline_image_dictionary_expands_indexed_color_space_arrays() {
        let dictionary = pdf_object_reader::dictionary::Dictionary::from_iter(BTreeMap::from([(
            Vec::from(b"CS"),
            ObjectVariant::Array(
                vec![
                    pdf_object_reader::pdf_string::PdfString::from(
                        b"I",
                        pdf_object_reader::string_kind::StringKind::Name,
                    ),
                    pdf_object_reader::pdf_string::PdfString::from(
                        b"RGB",
                        pdf_object_reader::string_kind::StringKind::Name,
                    ),
                    ObjectVariant::Integer(1),
                    pdf_object_reader::pdf_string::PdfString::from(
                        vec![10, 11, 12, 20, 21, 22],
                        pdf_object_reader::string_kind::StringKind::Hexadecimal,
                    ),
                ]
                .into(),
            ),
        )]));

        let normalized = normalize_inline_image_dictionary(dictionary);

        assert_eq!(
            normalized.get(b"ColorSpace".as_slice()),
            Some(&ObjectVariant::Array(
                vec![
                    pdf_object_reader::pdf_string::PdfString::from(
                        b"Indexed",
                        pdf_object_reader::string_kind::StringKind::Name
                    ),
                    pdf_object_reader::pdf_string::PdfString::from(
                        b"DeviceRGB",
                        pdf_object_reader::string_kind::StringKind::Name
                    ),
                    ObjectVariant::Integer(1),
                    pdf_object_reader::pdf_string::PdfString::from(
                        vec![10, 11, 12, 20, 21, 22],
                        pdf_object_reader::string_kind::StringKind::Hexadecimal
                    ),
                ]
                .into()
            ))
        );
    }

    #[test]
    fn inline_image_shares_unfiltered_samples() {
        let data = Bytes::from_static(&[1, 2]);
        let image = PdfImage::inline(
            gray_dictionary(),
            data.clone(),
            &mut pdf_object_reader::ObjectReader::new(EmptySource).session(),
        )
        .expect("unfiltered image should be constructed")
        .resolve(|_| None)
        .expect("inline image should resolve")
        .expect("inline image names no color space resource")
        .into_owned();

        assert_eq!(image.shared_data().as_ptr(), data.as_ptr());
    }

    #[test]
    fn inline_image_applies_filters_during_construction() {
        let mut dictionary = gray_dictionary();
        dictionary.insert(
            b"F".to_vec(),
            pdf_object_reader::pdf_string::PdfString::from(
                b"ASCIIHexDecode",
                pdf_object_reader::string_kind::StringKind::Name,
            ),
        );

        let image = PdfImage::inline(
            dictionary,
            b"2A>".to_vec(),
            &mut pdf_object_reader::ObjectReader::new(EmptySource).session(),
        )
        .expect("filter should decode during construction")
        .resolve(|_| None)
        .expect("inline image should resolve")
        .expect("inline image names no color space resource")
        .into_owned();

        assert_eq!(image.shared_data().as_ref(), &[0x2A]);
    }

    #[test]
    fn invalid_metadata_is_rejected_during_construction() {
        let error = PdfImage::inline(
            Dictionary::default(),
            vec![1],
            &mut pdf_object_reader::ObjectReader::new(EmptySource).session(),
        )
        .expect_err("invalid metadata should prevent construction");

        assert!(matches!(
            error,
            crate::error::PdfImageError::InvalidImageDimensions { .. }
        ));
    }

    #[test]
    fn inline_image_reads_color_space_named_in_resources() {
        let name = |value: &[u8]| {
            pdf_object_reader::pdf_string::PdfString::from(
                value,
                pdf_object_reader::string_kind::StringKind::Name,
            )
        };
        let indexed = pdf_object_reader::ObjectReader::new(EmptySource)
            .read::<pdf_color_space::color_space::ColorSpace>(&ObjectVariant::Array(
                vec![
                    name(b"Indexed"),
                    name(b"DeviceRGB"),
                    ObjectVariant::Integer(1),
                    pdf_object_reader::pdf_string::PdfString::from(
                        vec![10, 11, 12, 20, 21, 22],
                        pdf_object_reader::string_kind::StringKind::Hexadecimal,
                    ),
                ]
                .into(),
            ))
            .expect("indexed color space should read");
        let image = PdfImage::inline(
            Dictionary::from_iter(BTreeMap::from([
                (Vec::from(b"BPC"), ObjectVariant::Integer(8)),
                (Vec::from(b"CS"), name(b"CS0")),
                (Vec::from(b"H"), ObjectVariant::Integer(1)),
                (Vec::from(b"W"), ObjectVariant::Integer(2)),
            ])),
            vec![0, 1],
            &mut pdf_object_reader::ObjectReader::new(EmptySource).session(),
        )
        .expect("inline image naming a color space resource should be read");

        assert!(
            image
                .resolve(|_| None)
                .expect("a missing resource is not an error")
                .is_none()
        );
        let resolved = image
            .resolve(|resource| (resource == b"CS0").then_some(indexed))
            .expect("image should fit the indexed color space")
            .expect("color space resource should be found");
        let decoded = resolved.decode(None).expect("image should decode");

        assert_eq!(decoded.data.as_ref(), &[10, 11, 12, 255, 20, 21, 22, 255]);
    }

    fn gray_dictionary() -> Dictionary {
        Dictionary::from_iter(BTreeMap::from([
            (Vec::from(b"BPC"), ObjectVariant::Integer(8)),
            (
                Vec::from(b"CS"),
                pdf_object_reader::pdf_string::PdfString::from(
                    b"G",
                    pdf_object_reader::string_kind::StringKind::Name,
                ),
            ),
            (Vec::from(b"H"), ObjectVariant::Integer(1)),
            (Vec::from(b"W"), ObjectVariant::Integer(2)),
        ]))
    }
}
