//! Comparing how pages look.

use num_traits::ToPrimitive;
use pdf_compare::{AppearanceTolerance, PageImage, PageLook};
use pdf_graphics::{Size, rect::Rect, transform::Transform};

use crate::{Error, Page, Raster};

/// The length of the longer edge of the image that a [`PageLook`] is made from, in pixels.
const LOOK_EDGE: f32 = 128.0;

/// Where two pages look different.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PageDifference {
    /// The areas that differ, from the top to the bottom as displayed.
    pub areas: Vec<DifferingArea>,
    /// Whether the displayed sizes of the pages differ.
    pub is_size_changed: bool,
}

/// An area that looks different, in the coordinates of the unrotated pages.
///
/// It has the same distance from the top left corner of both pages, as they are displayed, so it
/// can be outside the smaller one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DifferingArea {
    /// The area on the page before.
    pub before: Rect,
    /// The area on the page after.
    pub after: Rect,
}

impl PageDifference {
    /// Whether the pages look the same.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.areas.is_empty() && !self.is_size_changed
    }
}

impl Page<'_> {
    /// Draws this page and `after` at `scale` pixels per point, without annotations, and returns
    /// where they differ by more than `tolerance`.
    pub fn compare_appearance(
        &self,
        after: &Page<'_>,
        scale: f32,
        tolerance: AppearanceTolerance,
    ) -> Result<PageDifference, Error> {
        let before_raster = self.rasterize(scale)?;
        let after_raster = after.rasterize(scale)?;
        let before_pixels = before_raster.rgba()?;
        let after_pixels = after_raster.rgba()?;
        let difference = tolerance.compare(
            &before_raster.image(&before_pixels)?,
            &after_raster.image(&after_pixels)?,
        );
        let before_page = self.pixels_to_page(&before_raster)?;
        let after_page = after.pixels_to_page(&after_raster)?;
        let areas = difference.areas.iter().map(|area| {
            let edges = [area.left, area.top, area.right, area.bottom];
            let edges = edges.map(|edge| edge.to_f32().unwrap_or_default());
            let area = Rect::from(edges);
            DifferingArea {
                before: before_page.map_rect(&area),
                after: after_page.map_rect(&area),
            }
        });
        Ok(PageDifference {
            areas: areas.collect(),
            is_size_changed: difference.is_size_changed,
        })
    }

    /// How the page looks from afar, for
    /// [`PageMatching::match_textless`](pdf_compare::PageMatching::match_textless).
    pub fn look(&self) -> Result<PageLook, Error> {
        let size = self.size();
        let raster = self.rasterize(LOOK_EDGE / size.width.max(size.height))?;
        Ok(PageLook::new(&raster.image(&raster.rgba()?)?))
    }

    /// Maps the pixels of `raster`, which shows the page, to the coordinates of the page.
    fn pixels_to_page(&self, raster: &Raster) -> Result<Transform, Error> {
        let size = Size {
            width: raster.width().to_f32().unwrap_or_default(),
            height: raster.height().to_f32().unwrap_or_default(),
        };
        let viewport = self.pdf_page()?.viewport(None, size);
        let viewport = viewport.map_err(|_| Error::MissingPageBox {
            index: self.index(),
        })?;
        Ok(*viewport.device_to_page())
    }
}

impl Raster {
    /// Wraps `pixels`, which are those of the raster, to compare them.
    fn image<'a>(&self, pixels: &'a [u8]) -> Result<PageImage<'a>, Error> {
        let edge = |length: u32| usize::try_from(length).map_err(|_| Error::PixelReadback);
        let image = PageImage::new(edge(self.width())?, edge(self.height())?, pixels);
        image.map_err(|_| Error::PixelReadback)
    }
}
