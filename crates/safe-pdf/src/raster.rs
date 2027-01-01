//! CPU rasterization of pages through Skia.

use crate::{Error, Page, PageSize};
use num_traits::ToPrimitive;
use pdf_graphics::{PageImage, Size};
use pdf_graphics_skia::skia_canvas_backend::SkiaCanvasBackend;
use pdf_scan::Skew;
use skia_safe::{AlphaType, Color, ColorType, EncodedImageFormat, Image, ImageInfo, surfaces};

/// The largest raster edge, in pixels.
const MAX_EDGE: u16 = 16_384;

/// Bytes per RGBA pixel.
const RGBA_BYTES: usize = 4;

/// Whole-pixel raster dimensions.
#[derive(Debug, Clone, Copy)]
struct PixelSize {
    width: u16,
    height: u16,
}

impl PixelSize {
    /// Scales a page size in points by `scale` and rounds each edge up to whole pixels.
    fn scaled(size: PageSize, scale: f32) -> Result<Self, Error> {
        let width = size.width * scale;
        let height = size.height * scale;
        let edge = |value: f32| {
            value
                .ceil()
                .to_u16()
                .filter(|pixels| (1..=MAX_EDGE).contains(pixels))
        };
        Ok(Self {
            width: edge(width).ok_or(Error::RasterSize { width, height })?,
            height: edge(height).ok_or(Error::RasterSize { width, height })?,
        })
    }
}

/// A page drawn into an RGBA pixel buffer on a white background.
pub struct Raster {
    image: Image,
    size: PixelSize,
}

impl Raster {
    /// Returns the width in pixels.
    pub fn width(&self) -> u32 {
        u32::from(self.size.width)
    }

    /// Returns the height in pixels.
    pub fn height(&self) -> u32 {
        u32::from(self.size.height)
    }

    /// Returns the pixels as unpremultiplied RGBA rows, top to bottom.
    pub fn rgba(&self) -> Result<Vec<u8>, Error> {
        let row_bytes = usize::from(self.size.width)
            .checked_mul(RGBA_BYTES)
            .ok_or(Error::PixelReadback)?;
        let total = row_bytes
            .checked_mul(usize::from(self.size.height))
            .ok_or(Error::PixelReadback)?;
        let mut pixels = vec![0; total];
        let info = ImageInfo::new(
            (i32::from(self.size.width), i32::from(self.size.height)),
            ColorType::RGBA8888,
            AlphaType::Unpremul,
            None,
        );
        let read = self.image.read_pixels(
            &info,
            &mut pixels,
            row_bytes,
            (0, 0),
            skia_safe::image::CachingHint::Disallow,
        );
        if !read {
            return Err(Error::PixelReadback);
        }
        Ok(pixels)
    }

    /// Measures how far the lines of text are turned, for
    /// [`Editor::straighten_page`](crate::Editor::straighten_page). `None` when that cannot be
    /// told, as for a page without text.
    pub fn skew(&self) -> Result<Option<Skew>, Error> {
        Ok(Skew::measure(&self.image(&self.rgba()?)?))
    }

    /// Wraps `pixels`, which are those of the raster.
    pub(crate) fn image<'a>(&self, pixels: &'a [u8]) -> Result<PageImage<'a>, Error> {
        let (width, height) = (usize::from(self.size.width), usize::from(self.size.height));
        PageImage::new(width, height, pixels).map_err(|_| Error::PixelReadback)
    }

    /// Encodes the pixels as a PNG file.
    pub fn png(&self) -> Result<Vec<u8>, Error> {
        let data = self
            .image
            .encode(None, EncodedImageFormat::PNG, None)
            .ok_or(Error::PngEncoding)?;
        Ok(data.as_bytes().to_vec())
    }
}

impl Page<'_> {
    /// Draws the page content (without annotations) for an OCR engine, with the pixels of its scan
    /// but between 300 and 600 DPI, and fewer on very large pages.
    ///
    /// [`Editor::add_recognized_text`](crate::Editor::add_recognized_text) takes the words that
    /// are found, with their places on this image.
    pub fn rasterize_for_recognition(&self) -> Result<Raster, Error> {
        let PageSize { width, height } = self.size();
        self.rasterize(self.scan()?.recognition_scale(Size::new(width, height)))
    }

    /// Draws the page content (without annotations) at `scale` pixels per point.
    ///
    /// A scale of 1 gives 72 DPI; 2 gives 144 DPI. Each edge is rounded up to whole
    /// pixels and must be between 1 and 16384 pixels.
    pub fn rasterize(&self, scale: f32) -> Result<Raster, Error> {
        let size = PixelSize::scaled(self.size(), scale)?;
        let mut surface =
            surfaces::raster_n32_premul((i32::from(size.width), i32::from(size.height)))
                .ok_or(Error::SurfaceAllocation)?;
        surface.canvas().clear(Color::WHITE);
        let mut backend = SkiaCanvasBackend {
            surface: &mut surface,
            width: f32::from(size.width),
            height: f32::from(size.height),
        };
        self.render(&mut backend)?;
        Ok(Raster {
            image: surface.image_snapshot(),
            size,
        })
    }
}
