//! Images.

use bytes::Bytes;
use pdf_graphics::Image;
use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    encode::ToPdfObject,
    error::WriteResult,
    object_store::ObjectStore,
    resource_builder::{Resource, ResourceCategory},
};

/// An image to embed.
#[derive(Debug, Clone)]
pub struct ImageXObject {
    /// The image data.
    data: ImageData,
}

/// Where an image's samples come from.
#[derive(Debug, Clone)]
enum ImageData {
    /// A JPEG file, embedded without recompressing it.
    Jpeg(Bytes),
    /// A JPEG 2000 file, embedded without recompressing it.
    Jpeg2000(Bytes),
    /// Pixels, compressed losslessly. An alpha channel becomes a soft mask.
    Pixels(Image),
}

impl ImageXObject {
    /// Embeds a JPEG file as it is.
    ///
    /// # Errors
    /// Fails when `file` has no JPEG frame header.
    pub fn from_jpeg(file: Bytes) -> WriteResult<Self> {
        todo!("validate the frame header")
    }

    /// Embeds a JPEG 2000 file as it is.
    ///
    /// # Errors
    /// Fails when `file` has no JPEG 2000 header.
    pub fn from_jpeg_2000(file: Bytes) -> WriteResult<Self> {
        todo!("validate the image header")
    }

    /// Embeds pixels.
    ///
    /// # Errors
    /// Fails when the pixel data does not match the declared dimensions.
    pub fn from_pixels(image: Image) -> WriteResult<Self> {
        image.validate()?;
        Ok(Self {
            data: ImageData::Pixels(image),
        })
    }
}

impl Resource for ImageXObject {
    const CATEGORY: ResourceCategory = ResourceCategory::XObject;
}

impl ToPdfObject for ImageXObject {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write an image stream, with the alpha channel as a separate /SMask")
    }
}
