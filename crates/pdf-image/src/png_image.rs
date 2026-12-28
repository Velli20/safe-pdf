//! Decoding of PNG files, which PDF cannot hold as they are.

use std::io::Cursor;

use bytes::Bytes;
use pdf_graphics::{Image, PixelFormat};
use png::{ColorType, Decoder, OutputInfo, Transformations};

use crate::{
    error::{ImageFileError, ImageRasterError},
    raster::pixel_buffer,
};

/// The bytes every PNG file starts with.
pub(crate) const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// The samples of a PNG file, 8 bits each, without a palette.
pub(crate) struct PngImage {
    /// The samples, row by row.
    samples: Vec<u8>,
    /// Their arrangement.
    layout: OutputInfo,
}

impl PngImage {
    /// Decodes `file`.
    ///
    /// # Errors
    /// Fails when `file` is malformed or its pixels do not fit in memory.
    pub(crate) fn decode(file: Bytes) -> Result<Self, ImageFileError> {
        let malformed = |_| ImageFileError::Malformed { format: "PNG" };
        let mut decoder = Decoder::new(Cursor::new(file));
        decoder.set_transformations(Transformations::EXPAND | Transformations::STRIP_16);
        let mut reader = decoder.read_info().map_err(malformed)?;
        let size = reader
            .output_buffer_size()
            .ok_or(ImageRasterError::ResourceLimit)?;
        let mut samples = pixel_buffer(size, 1, 1)?;
        samples.resize(size, 0);
        let layout = reader.next_frame(&mut samples).map_err(malformed)?;
        Ok(Self { samples, layout })
    }

    /// The pixels, with the opacity of each if the file has it.
    ///
    /// # Errors
    /// Fails when they do not fit in memory.
    pub(crate) fn into_image(self) -> Result<Image, ImageRasterError> {
        let Self { samples, layout } = self;
        let width = usize::try_from(layout.width)?;
        let height = usize::try_from(layout.height)?;
        let rgba_buffer = || pixel_buffer(width, height, PixelFormat::RGBA8888.bytes_per_pixel());
        let (data, pixel_format) = match layout.color_type {
            ColorType::Grayscale => (samples, PixelFormat::Gray8),
            ColorType::GrayscaleAlpha => {
                let mut pixels = rgba_buffer()?;
                for [gray, alpha] in samples.as_chunks().0 {
                    pixels.extend([gray, gray, gray, alpha]);
                }
                (pixels, PixelFormat::RGBA8888)
            }
            ColorType::Rgb => {
                let mut pixels = rgba_buffer()?;
                for [red, green, blue] in samples.as_chunks().0 {
                    pixels.extend([red, green, blue, &u8::MAX]);
                }
                (pixels, PixelFormat::RGBA8888)
            }
            ColorType::Rgba => (samples, PixelFormat::RGBA8888),
            ColorType::Indexed => {
                return Err(ImageRasterError::InvalidInput("palette was not expanded"));
            }
        };
        Ok(Image {
            data: data.into(),
            width,
            height,
            pixel_format,
            interpolate: false,
        })
    }
}
