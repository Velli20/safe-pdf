//! Images.

use bytes::Bytes;
use pdf_filter::jpeg_frame::{JpegFrameHeader, JpegProcess};
use pdf_graphics::{Image, PixelFormat};
use pdf_jpeg2000::{
    Decoder, DecoderLimits, DecoderOptions, InputFormat, Jpeg2000Error, container::ChannelKind,
};
use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    device_color::DeviceColor,
    dictionary_encoder::DictionaryEncoder,
    error::{WriteError, WriteResult},
    object_ref::ObjectRef,
    object_store::ObjectStore,
    object_write_error::ObjectWriteResult,
    resource_builder::{Resource, ResourceCategory},
    to_pdf_object::ToPdfObject,
};

/// The color of pixels that are only a coverage.
const BLACK: u8 = 0;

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
    Jpeg(JpegImage),
    /// A JPEG 2000 file, embedded without recompressing it.
    Jpeg2000(Jpeg2000Image),
    /// Pixels, compressed losslessly. An alpha channel becomes a soft mask.
    Pixels(PixelImage),
}

impl ImageXObject {
    /// Embeds a JPEG or JPEG 2000 file as it is.
    ///
    /// # Errors
    /// Fails as [`Self::from_jpeg`] and [`Self::from_jpeg_2000`] do.
    pub fn from_file(file: Bytes) -> WriteResult<Self> {
        const JPEG_SIGNATURE: &[u8] = &[0xff, 0xd8];
        if file.starts_with(JPEG_SIGNATURE) {
            Self::from_jpeg(file)
        } else {
            Self::from_jpeg_2000(file)
        }
    }

    /// Embeds a JPEG file as it is.
    ///
    /// # Errors
    /// Fails when `file` has no JPEG frame header, or one PDF does not support.
    pub fn from_jpeg(file: Bytes) -> WriteResult<Self> {
        JpegImage::new(file).map(|image| Self {
            data: ImageData::Jpeg(image),
        })
    }

    /// Embeds a JPEG 2000 file as it is. PDF requires a JP2 or JPX file, not a bare
    /// codestream.
    ///
    /// # Errors
    /// Fails when `file` has no JPEG 2000 header.
    pub fn from_jpeg_2000(file: Bytes) -> WriteResult<Self> {
        Jpeg2000Image::new(file).map(|image| Self {
            data: ImageData::Jpeg2000(image),
        })
    }

    /// Embeds pixels.
    ///
    /// # Errors
    /// Fails when the pixel data does not match the declared dimensions.
    pub fn from_pixels(image: Image) -> WriteResult<Self> {
        image.validate()?;
        Ok(Self {
            data: ImageData::Pixels(PixelImage(image)),
        })
    }
}

impl Resource for ImageXObject {
    const CATEGORY: ResourceCategory = ResourceCategory::XObject;
}

impl ToPdfObject for ImageXObject {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        match &self.data {
            ImageData::Jpeg(image) => image.to_pdf_object(objects),
            ImageData::Jpeg2000(image) => image.to_pdf_object(objects),
            ImageData::Pixels(image) => image.to_pdf_object(objects),
        }
    }
}

/// A JPEG file with what its frame header declares.
#[derive(Debug, Clone)]
struct JpegImage {
    /// The file.
    file: Bytes,
    /// The frame header.
    frame: JpegFrameHeader,
    /// The color space of its samples.
    color_space: DeviceColor,
}

impl JpegImage {
    /// Reads the frame header of `file`.
    fn new(file: Bytes) -> WriteResult<Self> {
        JpegFrameHeader::find(&file)
            .filter(|frame| {
                frame.process != JpegProcess::Other
                    && frame.precision == 8
                    && frame.width > 0
                    && frame.height > 0
            })
            .and_then(|frame| {
                Some(Self {
                    file,
                    color_space: DeviceColor::from_component_count(frame.components)?,
                    frame,
                })
            })
            .ok_or(WriteError::MalformedImage { format: "JPEG" })
    }
}

impl ToPdfObject for JpegImage {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut dictionary = ImageDimensions {
            width: i64::from(self.frame.width),
            height: i64::from(self.frame.height),
        }
        .describe(objects)?;
        dictionary.name(b"ColorSpace", self.color_space.name());
        dictionary.entry(b"BitsPerComponent", &8)?;
        if self.frame.adobe && self.color_space == DeviceColor::Cmyk {
            dictionary.entry(b"Decode", [1, 0].repeat(4).as_slice())?;
        }
        Ok(dictionary.finish_encoded_stream(b"DCTDecode", self.file.clone()))
    }
}

/// A JPEG 2000 file with what its headers declare.
#[derive(Debug, Clone)]
struct Jpeg2000Image {
    /// The file.
    file: Bytes,
    /// The width in pixels.
    width: u32,
    /// The height in pixels.
    height: u32,
    /// The kind of its opacity channel, if it has one.
    opacity: Option<ChannelKind>,
}

impl Jpeg2000Image {
    /// Reads the headers of `file`. It comes from the host, so its size is not limited.
    fn new(file: Bytes) -> WriteResult<Self> {
        let malformed = |_: Jpeg2000Error| WriteError::MalformedImage {
            format: "JPEG 2000",
        };
        let options = DecoderOptions {
            format: InputFormat::Auto,
            limits: DecoderLimits {
                max_input_bytes: usize::MAX,
                max_pixels: u64::MAX,
                max_components: u16::MAX,
                max_tiles: u32::MAX,
                max_working_bytes: usize::MAX,
            },
        };
        let decoder = Decoder::new(&file, options)
            .parse_header()
            .map_err(malformed)?;
        let header = decoder.header();
        if header.format() == InputFormat::Codestream {
            return Err(WriteError::MalformedImage {
                format: "JPEG 2000",
            });
        }
        let size = header.main().size().image_size();
        let opacity = header.channels().opacity().map_err(malformed)?;
        Ok(Self {
            width: size.width,
            height: size.height,
            opacity: opacity.map(|channel| channel.kind),
            file: file.clone(),
        })
    }
}

impl ToPdfObject for Jpeg2000Image {
    /// The file declares its own color space and sample size, so the dictionary has neither.
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut dictionary = ImageDimensions {
            width: i64::from(self.width),
            height: i64::from(self.height),
        }
        .describe(objects)?;
        match self.opacity {
            Some(ChannelKind::Opacity) => dictionary.entry(b"SMaskInData", &1)?,
            Some(ChannelKind::PremultipliedOpacity) => dictionary.entry(b"SMaskInData", &2)?,
            _ => {}
        }
        Ok(dictionary.finish_encoded_stream(b"JPXDecode", self.file.clone()))
    }
}

/// Samples of 8 bits in a device color space.
struct SampledImage {
    /// The width in pixels.
    width: usize,
    /// The height in pixels.
    height: usize,
    /// The color space.
    color_space: DeviceColor,
    /// Whether to smooth the image when it is enlarged.
    interpolate: bool,
    /// The opacity of each pixel, unless all are opaque.
    soft_mask: Option<ObjectRef<SampledImage>>,
    /// The samples.
    samples: Bytes,
}

impl ToPdfObject for SampledImage {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut dictionary = ImageDimensions {
            width: i64::try_from(self.width)?,
            height: i64::try_from(self.height)?,
        }
        .describe(objects)?;
        dictionary.name(b"ColorSpace", self.color_space.name());
        dictionary.entry(b"BitsPerComponent", &8)?;
        if self.interpolate {
            dictionary.entry(b"Interpolate", &true)?;
        }
        dictionary.optional(b"SMask", self.soft_mask)?;
        Ok(dictionary.finish_stream(self.samples.clone()))
    }
}

/// Pixels, whose opacity is written as an image of its own.
#[derive(Debug, Clone)]
struct PixelImage(Image);

impl ToPdfObject for PixelImage {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let Self(image) = self;
        let coverage: Option<Bytes> = match image.pixel_format {
            PixelFormat::Gray8 => None,
            PixelFormat::Alpha8 => Some(image.data.clone()),
            PixelFormat::RGBA8888 => {
                let opaque = image.rgba_pixels().all(|[.., alpha]| alpha == u8::MAX);
                (!opaque).then(|| image.rgba_pixels().map(|[.., alpha]| alpha).collect())
            }
        };
        let gray = |samples| SampledImage {
            width: image.width,
            height: image.height,
            color_space: DeviceColor::Gray,
            interpolate: image.interpolate,
            soft_mask: None,
            samples,
        };
        let soft_mask = coverage
            .map(|coverage| objects.add(&gray(coverage)))
            .transpose()?;
        let base = match image.pixel_format {
            PixelFormat::Gray8 => gray(image.data.clone()),
            PixelFormat::Alpha8 => gray(vec![BLACK; image.data.len()].into()),
            PixelFormat::RGBA8888 => SampledImage {
                color_space: DeviceColor::Rgb,
                ..gray(
                    image
                        .rgba_pixels()
                        .flat_map(|[red, green, blue, _]| [red, green, blue])
                        .collect(),
                )
            },
        };
        SampledImage { soft_mask, ..base }.to_pdf_object(objects)
    }
}

/// The size of an image in pixels.
struct ImageDimensions {
    /// The number of columns.
    width: i64,
    /// The number of rows.
    height: i64,
}

impl ImageDimensions {
    /// Creates an encoder of the dictionary of an image of this size.
    fn describe(self, objects: &mut ObjectStore) -> ObjectWriteResult<DictionaryEncoder<'_>> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"XObject");
        dictionary.name(b"Subtype", b"Image");
        dictionary.entry(b"Width", &self.width)?;
        dictionary.entry(b"Height", &self.height)?;
        Ok(dictionary)
    }
}
