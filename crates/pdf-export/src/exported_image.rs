//! Image files.

use bytes::Bytes;
use pdf_graphics::{Image, PixelFormat};
use pdf_image::raster::pixel_buffer;
use png::{BitDepth, ColorType, Encoder};

/// An image as a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportedImage {
    /// The format of the file.
    pub format: ImageFormat,
    /// The content of the file.
    pub data: Bytes,
}

/// The format of an image file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImageFormat {
    /// JPEG, as it is in the document.
    Jpeg,
    /// PNG, with the pixels of an image that the document stores in another way.
    Png,
}

impl ImageFormat {
    /// The usual extension of such files.
    #[must_use]
    pub fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
        }
    }
}

impl ExportedImage {
    /// The name of the file of the image with this `index`, which [`DocumentBlocks::to_markdown`]
    /// refers to.
    ///
    /// [`DocumentBlocks::to_markdown`]: crate::DocumentBlocks::to_markdown
    #[must_use]
    pub fn file_name(&self, index: usize) -> String {
        let number = index.saturating_add(1);
        format!("image{number}.{}", self.format.extension())
    }
}

/// How the rows and columns of an image are turned when it is displayed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) struct ImageTurn {
    /// Whether its rows are displayed as columns.
    pub(crate) is_transposed: bool,
    /// Whether its columns come from the last to the first.
    pub(crate) reverses_columns: bool,
    /// Whether its rows come from the last to the first.
    pub(crate) reverses_rows: bool,
}

impl ImageTurn {
    /// The index in `image` of the pixel displayed at `x` and `y`.
    fn source(self, image: &Image, x: usize, y: usize) -> usize {
        let (column, row) = if self.is_transposed { (y, x) } else { (x, y) };
        let from_end = |place: usize, count: usize| count.saturating_sub(place).saturating_sub(1);
        let column = if self.reverses_columns {
            from_end(column, image.width)
        } else {
            column
        };
        let row = if self.reverses_rows {
            from_end(row, image.height)
        } else {
            row
        };
        row.saturating_mul(image.width).saturating_add(column)
    }

    /// Writes the pixels of `image`, turned, as a PNG file; `None` when they are incomplete or do
    /// not fit in memory.
    pub(crate) fn png_file(self, image: &Image) -> Option<ExportedImage> {
        image.validate().ok()?;
        let (width, height) = if self.is_transposed {
            (image.height, image.width)
        } else {
            (image.width, image.height)
        };
        let is_opaque = image.rgba_pixels().all(|[.., alpha]| alpha == u8::MAX);
        let color = match image.pixel_format {
            PixelFormat::Gray8 => ColorType::Grayscale,
            _ if is_opaque => ColorType::Rgb,
            _ => ColorType::Rgba,
        };
        let samples = color.samples();
        let mut pixels = pixel_buffer(width, height, samples).ok()?;
        for y in 0..height {
            for x in 0..width {
                let pixel = image.pixel(self.source(image, x, y));
                pixels.extend_from_slice(pixel.get(..samples)?);
            }
        }

        let mut file = Vec::new();
        let mut encoder = Encoder::new(
            &mut file,
            u32::try_from(width).ok()?,
            u32::try_from(height).ok()?,
        );
        encoder.set_color(color);
        encoder.set_depth(BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&pixels).ok()?;
        writer.finish().ok()?;
        Some(ExportedImage {
            format: ImageFormat::Png,
            data: file.into(),
        })
    }
}
