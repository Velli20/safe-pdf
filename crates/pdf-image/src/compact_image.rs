//! Images encoded again to take less space.

use bytes::Bytes;
use jpeg_encoder::{ColorType as JpegColor, Encoder as JpegEncoder};
use pdf_color_space::{color_space::ColorSpace, device_color::DeviceColor};
use pdf_filter::image_payload::ImagePayload;
use pdf_graphics::rect::Rect;
use png::{BitDepth, ColorType as PngColor, Compression, Encoder as PngEncoder, Filter};

use crate::{
    PdfImage, PdfImageError,
    png_image::PNG_SIGNATURE,
    reduced_image::{BoxReduction, PixelLayout},
    sample_raster::SampleRaster,
    smask_in_data::SMaskInData,
};

/// The bytes of a PNG chunk before its data, which are its length and type, and those after it.
const CHUNK_HEADER: usize = 8;
const CHUNK_CHECKSUM: usize = 4;

/// How to make the data of an image smaller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageCompaction {
    /// The side of the blocks of pixels that become one pixel; 1 keeps all pixels.
    pub factor: usize,
    /// The quality of JPEG data, from 1 to 100.
    pub quality: u8,
    /// Whether images without loss become JPEG images.
    pub allows_loss: bool,
}

/// An image encoded again.
#[derive(Debug, Clone, PartialEq)]
pub struct CompactImage {
    /// The size in pixels.
    pub size: Rect<usize>,
    /// The samples, 8 bits each.
    pub samples: CompactSamples,
    /// The color the samples are in when it is not the color space of the image any more, so that
    /// its `/Decode` does not apply either.
    pub converted: Option<DeviceColor>,
}

/// The encoded samples of an image.
#[derive(Debug, Clone, PartialEq)]
pub enum CompactSamples {
    /// A JPEG file, for the DCT filter.
    Jpeg(Bytes),
    /// Data for the Flate filter with the predictors of PNG.
    Png {
        /// The data.
        data: Bytes,
        /// The samples of each pixel.
        components: usize,
    },
}

impl CompactSamples {
    /// The encoded bytes.
    #[must_use]
    pub fn data(&self) -> &Bytes {
        match self {
            Self::Jpeg(data) | Self::Png { data, .. } => data,
        }
    }
}

impl PdfImage {
    /// Encodes the image again as `compaction` says. An image with loss becomes a JPEG image.
    ///
    /// `None` when its pixels cannot be averaged or encoded without changing what it means, such as
    /// those of palettes, stencils, inks or color keys and samples of other than 8 bits, or when
    /// an image with loss would only lose more.
    ///
    /// # Errors
    /// Fails when the image cannot be decoded or encoded.
    pub fn compact(
        &self,
        compaction: &ImageCompaction,
    ) -> Result<Option<CompactImage>, PdfImageError> {
        if !self.has_plain_samples() {
            return Ok(None);
        }
        let is_lossy = !matches!(self.payload.decode()?, ImagePayload::Samples(_));
        if is_lossy && compaction.factor <= 1 {
            return Ok(None);
        }
        let raster = SampleRaster::decode(self)?;
        if raster.bits_per_component != 8 || raster.opacity.is_some() {
            return Ok(None);
        }
        let Some(layout) = raster.averaged_layout() else {
            return Ok(None);
        };
        let reduced = raster.reduced(layout, compaction.factor)?;
        let samples = if is_lossy || compaction.allows_loss {
            reduced.to_jpeg(layout, compaction.quality)?
        } else {
            Some(reduced.to_png(layout)?)
        };
        Ok(samples.map(|samples| CompactImage {
            size: reduced.size,
            samples,
            converted: reduced.converted,
        }))
    }

    /// Whether the samples are amounts of gray or of red, green and blue, and nothing else.
    fn has_plain_samples(&self) -> bool {
        let metadata = &self.metadata;
        if metadata.image_mask || metadata.color_key.is_some() {
            return false;
        }
        if metadata.smask_in_data != SMaskInData::default() {
            return false;
        }
        match &metadata.color_space {
            None
            | Some(
                ColorSpace::DeviceGray
                | ColorSpace::DeviceRGB
                | ColorSpace::CalGray(_)
                | ColorSpace::CalRGB(_),
            ) => true,
            Some(space @ ColorSpace::ICCBased(_)) => space.num_color_components() != 4,
            Some(_) => false,
        }
    }
}

impl SampleRaster {
    /// How pixels are averaged; `None` when they cannot be.
    fn averaged_layout(&self) -> Option<PixelLayout> {
        match self.components {
            1 => Some(PixelLayout::Gray),
            3 => Some(PixelLayout::Rgb),
            _ => None,
        }
    }

    /// The image with each block of `factor` by `factor` pixels averaged.
    fn reduced(self, layout: PixelLayout, factor: usize) -> Result<Self, PdfImageError> {
        if factor <= 1 {
            return Ok(self);
        }
        let (width, height) = (self.size.width(), self.size.height());
        let reduction = BoxReduction {
            factor,
            source_width: width,
            layout,
        };
        Ok(Self {
            samples: reduction.reduce(&self.samples, height)?,
            size: Rect::<usize>::from_size(width.div_ceil(factor), height.div_ceil(factor)),
            ..self
        })
    }

    /// The samples as a JPEG file; `None` when the image is too large for one.
    fn to_jpeg(
        &self,
        layout: PixelLayout,
        quality: u8,
    ) -> Result<Option<CompactSamples>, PdfImageError> {
        let (Ok(width), Ok(height)) = (
            u16::try_from(self.size.width()),
            u16::try_from(self.size.height()),
        ) else {
            return Ok(None);
        };
        let color = match layout {
            PixelLayout::Gray => JpegColor::Luma,
            PixelLayout::Rgb => JpegColor::Rgb,
            PixelLayout::Rgba => return Ok(None),
        };
        let mut file = Vec::new();
        // Optimized Huffman tables would save a little more, but the encoder then writes each
        // component in a scan of its own, which not every decoder reads correctly.
        JpegEncoder::new(&mut file, quality.clamp(1, 100))
            .encode(&self.samples, width, height, color)
            .map_err(|error| PdfImageError::Encoding(error.into()))?;
        Ok(Some(CompactSamples::Jpeg(file.into())))
    }

    /// The samples as the compressed data of a PNG file, which PDF can hold.
    fn to_png(&self, layout: PixelLayout) -> Result<CompactSamples, PdfImageError> {
        let encoding = |error: png::EncodingError| PdfImageError::Encoding(error.into());
        let side = |side: usize| {
            u32::try_from(side).map_err(|error| PdfImageError::Encoding(error.into()))
        };
        let mut file = Vec::new();
        let (width, height) = (side(self.size.width())?, side(self.size.height())?);
        let mut encoder = PngEncoder::new(&mut file, width, height);
        encoder.set_depth(BitDepth::Eight);
        encoder.set_color(match layout {
            PixelLayout::Gray => PngColor::Grayscale,
            PixelLayout::Rgb => PngColor::Rgb,
            PixelLayout::Rgba => PngColor::Rgba,
        });
        encoder.set_compression(Compression::High);
        encoder.set_filter(Filter::Adaptive);
        let mut writer = encoder.write_header().map_err(encoding)?;
        writer.write_image_data(&self.samples).map_err(encoding)?;
        writer.finish().map_err(encoding)?;
        Ok(CompactSamples::Png {
            data: PngChunks::new(&file).image_data().into(),
            components: self.components,
        })
    }
}

/// The chunks of a PNG file.
struct PngChunks<'a> {
    /// What follows the last chunk read.
    rest: &'a [u8],
}

/// A chunk of a PNG file.
struct PngChunk<'a> {
    /// Its type.
    kind: &'a [u8],
    /// Its data.
    data: &'a [u8],
}

impl<'a> PngChunks<'a> {
    /// Starts with the first chunk of `file`.
    fn new(file: &'a [u8]) -> Self {
        Self {
            rest: file.strip_prefix(PNG_SIGNATURE).unwrap_or_default(),
        }
    }

    /// The data of the image, which can be divided between chunks.
    fn image_data(self) -> Vec<u8> {
        let image = self.filter(|chunk| chunk.kind == b"IDAT");
        image.flat_map(|chunk| chunk.data).copied().collect()
    }
}

impl<'a> Iterator for PngChunks<'a> {
    type Item = PngChunk<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let (header, rest) = self.rest.split_at_checked(CHUNK_HEADER)?;
        let (length, kind) = header.split_first_chunk::<4>()?;
        let length = usize::try_from(u32::from_be_bytes(*length)).ok()?;
        let (data, rest) = rest.split_at_checked(length)?;
        self.rest = rest.get(CHUNK_CHECKSUM..)?;
        Some(PngChunk { kind, data })
    }
}
