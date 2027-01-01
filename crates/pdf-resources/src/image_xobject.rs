use crate::resource::Resource;
use bytes::Bytes;
use pdf_graphics::{Image, PixelFormat, rect::Rect};
use pdf_image::{Matte, PdfImage, PdfImageError, SoftMask};
use pdf_object_reader::{FromPdfObject, ObjectAccess, ObjectContext, ReadResult};
use std::sync::Arc;

/// An image XObject whose metadata was read with the document but whose samples are
/// decoded only when it is drawn.
///
/// The stream data stays encoded, so an open document holds no image rasters; each
/// [`Self::decode`] produces one that lives as long as its caller keeps it.
#[derive(Debug)]
pub struct ImageXObject {
    image: PdfImage,
    mask: Option<ImageMask>,
    /// The color a soft mask's image was preblended with, read when this is a soft mask.
    matte: Option<Matte>,
}

impl ImageXObject {
    /// Decodes the image and its mask into a raster.
    ///
    /// Returns `None` when the stream data cannot be decoded into samples, so the image
    /// cannot be drawn. A soft mask or stencil mask whose data cannot be decoded leaves
    /// the image unmasked.
    ///
    /// # Errors
    ///
    /// Returns [`PdfImageError`] when the image or its soft mask fails for any other
    /// reason.
    pub fn decode(&self) -> Result<Option<Image>, PdfImageError> {
        let soft_mask = match &self.mask {
            Some(mask) => mask.decode()?,
            None => None,
        };
        let soft_mask = soft_mask.as_ref().map(|coverage| SoftMask {
            coverage,
            matte: self.mask.as_ref().and_then(ImageMask::matte),
        });
        match self.image.decode(soft_mask) {
            Ok(image) => Ok(Some(image)),
            Err(error) if error.is_unreadable_data() => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Returns the JPEG file the image is stored as, if showing that file gives the image that
    /// [`Self::decode`] does.
    pub fn jpeg_file(&self) -> Option<Bytes> {
        if self.mask.is_some() {
            return None;
        }
        self.image.jpeg_file()
    }

    /// Returns the bounds of the pixels, without those of its mask.
    pub fn size(&self) -> Rect<usize> {
        self.image.size()
    }

    /// Returns whether the image has its own `/SMask`, which replaces the graphics
    /// state's soft mask when the image is painted.
    pub fn has_soft_mask(&self) -> bool {
        matches!(self.mask, Some(ImageMask::Soft(_)))
    }
}

impl FromPdfObject for ImageXObject {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let image = context.reborrow().decode::<PdfImage>()?;
        let mut dictionary = context.dictionary()?;
        let soft_mask = dictionary
            .optional::<ImageResource>(b"SMask")?
            .and_then(ImageResource::into_image);
        let mask = match soft_mask {
            Some(soft_mask) => Some(ImageMask::Soft(soft_mask)),
            None => dictionary
                .optional::<ImageResource>(b"Mask")?
                .and_then(ImageResource::into_image)
                .filter(|stencil| stencil.image.is_image_mask())
                .map(ImageMask::Stencil),
        };
        let matte = dictionary.lenient::<Matte>(b"Matte");
        Ok(Self { image, mask, matte })
    }
}

/// An image XObject, or unavailable when it cannot be read as one.
///
/// An object that is not a stream is unavailable, so an image's `/SMask` or `/Mask`
/// of `/None`, or a `/Mask` color-key array that the image's own decoding applies,
/// leaves it unmasked. So does a stream whose dimensions or filter chain are
/// malformed, or a mask that refers back to the image it masks.
pub(crate) enum ImageResource {
    Available(Arc<ImageXObject>),
    Unavailable,
}

impl ImageResource {
    /// Returns the image, or `None` when it is unavailable.
    fn into_image(self) -> Option<Arc<ImageXObject>> {
        match self {
            Self::Available(image) => Some(image),
            Self::Unavailable => None,
        }
    }
}

impl FromPdfObject for ImageResource {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        if !context.object().is_stream() {
            return Ok(Self::Unavailable);
        }
        match context.decode::<ImageXObject>() {
            Ok(image) => Ok(Self::Available(Arc::new(image))),
            Err(error) if PdfImage::is_unreadable(&error) || error.is_cyclic_reference() => {
                Ok(Self::Unavailable)
            }
            Err(error) => Err(error),
        }
    }
}

impl From<ImageResource> for Resource {
    fn from(image: ImageResource) -> Self {
        match image {
            ImageResource::Available(image) => Self::Image(image),
            ImageResource::Unavailable => Self::UnavailableImage,
        }
    }
}

/// What masks an image: its `/SMask` or, without one, its `/Mask` stencil.
#[derive(Debug)]
enum ImageMask {
    Soft(Arc<ImageXObject>),
    Stencil(Arc<ImageXObject>),
}

impl ImageMask {
    /// Returns the `/Matte` of a soft mask; a stencil mask has none.
    fn matte(&self) -> Option<&Matte> {
        match self {
            Self::Soft(mask) => mask.matte.as_ref(),
            Self::Stencil(_) => None,
        }
    }

    /// Decodes the mask into a raster whose coverage is the image's opacity.
    fn decode(&self) -> Result<Option<Image>, PdfImageError> {
        match self {
            Self::Soft(mask) => mask.decode(),
            // A stencil decodes to coverage in alpha, 255 where the image is painted.
            // As gray, that coverage reads as soft-mask opacity.
            Self::Stencil(mask) => Ok(mask.decode()?.map(|mask| match mask.pixel_format {
                PixelFormat::Alpha8 => Image {
                    pixel_format: PixelFormat::Gray8,
                    ..mask
                },
                _ => mask,
            })),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::collections::BTreeMap;

    use pdf_graphics::PixelFormat;
    use pdf_object_reader::{
        EmptySource, dictionary::Dictionary, object_variant::ObjectVariant, pdf_string::PdfString,
        stream::StreamObject, string_kind::StringKind,
    };

    use super::ImageResource;

    fn name(value: &[u8]) -> ObjectVariant {
        PdfString::from(value, StringKind::Name)
    }

    fn image_stream(entries: Vec<(&[u8], ObjectVariant)>, data: Vec<u8>) -> ObjectVariant {
        let mut dictionary = BTreeMap::from([
            (Vec::from(b"Subtype"), name(b"Image")),
            (Vec::from(b"Width"), ObjectVariant::Integer(2)),
            (Vec::from(b"Height"), ObjectVariant::Integer(1)),
        ]);
        dictionary.extend(
            entries
                .into_iter()
                .map(|(key, value)| (Vec::from(key), value)),
        );
        ObjectVariant::Stream(StreamObject::new(
            1,
            0,
            Dictionary::from_iter(dictionary),
            data,
        ))
    }

    #[test]
    fn stencil_mask_hides_the_image_where_its_samples_are_one() {
        let stencil = image_stream(
            vec![(b"ImageMask", ObjectVariant::Boolean(true))],
            vec![0b0100_0000],
        );
        let image = image_stream(
            vec![
                (b"ColorSpace", name(b"DeviceGray")),
                (b"BitsPerComponent", ObjectVariant::Integer(8)),
                (b"Mask", stencil),
            ],
            vec![0x10, 0x20],
        );

        let resource = pdf_object_reader::ObjectReader::new(EmptySource)
            .read::<ImageResource>(&image)
            .expect("masked image should read");
        let ImageResource::Available(image) = resource else {
            unreachable!("masked image should be available");
        };
        let raster = image
            .decode()
            .expect("masked image should decode")
            .expect("masked image should have samples");

        assert_eq!(raster.pixel_format, PixelFormat::RGBA8888);
        let alphas: Vec<u8> = raster
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .map(|[_, _, _, alpha]| *alpha)
            .collect();
        assert_eq!(alphas, [255, 0]);
    }
}
