//! Pages that show a single image.

use pdf_graphics::{Size, point::Point, rect::Rect};
use pdf_image::ImageXObject;
use pdf_object_writer::ObjectRef;

use crate::{
    document_builder::DocumentBuilder,
    error::{WriteError, WriteResult},
    page::{Page, PageSetup},
};

/// The points in an inch.
const POINTS_PER_INCH: f32 = 72.0;

/// The size of a page that shows one image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ImagePage {
    /// As large as the image is at this many pixels per inch.
    Resolution(f32),
    /// The same for every image, which is centered and as large as the margins allow. The page is
    /// turned sideways when the image fits better then.
    Fixed {
        /// The size in points.
        size: Size,
        /// The least space on each side of the image, in points.
        margin: f32,
    },
}

/// Where an image is on its page.
struct ImagePlacement {
    /// The size of the page.
    page: Size,
    /// The edges of the image.
    bounds: Rect,
}

impl DocumentBuilder {
    /// Adds a page that shows only `image`, which is one of this document.
    ///
    /// The resolution and orientation that an image file states are not considered.
    ///
    /// # Errors
    /// Fails when `image` is not one of this document, or the page or the space for the image is
    /// empty or not finite.
    pub fn draw_image_page(
        &mut self,
        image: ObjectRef<ImageXObject>,
        page: &ImagePage,
    ) -> WriteResult<ObjectRef<Page>> {
        let pixels = self.assets().image_size(image);
        let ImagePlacement { page, bounds } = pixels
            .and_then(|pixels| page.place(pixels))
            .ok_or(WriteError::InvalidPlacement)?;
        self.draw_page(PageSetup::new(page), |canvas| {
            canvas.draw_image(image, &bounds);
            Ok(())
        })
    }
}

impl ImagePage {
    /// Places an image of `pixels`. `None` when there is no space for it.
    fn place(&self, pixels: Size) -> Option<ImagePlacement> {
        match *self {
            Self::Resolution(resolution) => {
                let scale = POINTS_PER_INCH / resolution;
                let page = Size::new(pixels.width * scale, pixels.height * scale);
                page.validate().then_some(ImagePlacement {
                    page,
                    bounds: Rect::new(page.width, page.height),
                })
            }
            Self::Fixed { size, margin } => {
                let is_wide = pixels.width > pixels.height;
                let page = if is_wide == (size.width > size.height) {
                    size
                } else {
                    Size::new(size.height, size.width)
                };
                let space = Rect::new(page.width, page.height).inset(margin);
                if !space.is_valid() || margin < 0.0 {
                    return None;
                }
                let scale = (space.width() / pixels.width).min(space.height() / pixels.height);
                let shown = Size::new(pixels.width * scale, pixels.height * scale);
                let center = Point::new(page.width / 2.0, page.height / 2.0);
                shown.validate().then_some(ImagePlacement {
                    page,
                    bounds: Rect::centered(center, shown),
                })
            }
        }
    }
}
