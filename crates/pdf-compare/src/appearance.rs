//! Comparing how pages look.

use std::ops::RangeInclusive;

use pdf_graphics::rect::Rect;

use crate::{differing_tiles::DifferingTiles, page_image::PageImage};

/// How much the pixels of two pages can differ without a difference being returned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppearanceTolerance {
    /// The largest difference of the red, green or blue of a pixel, of 255.
    pub color: u8,
    /// How many pixels edges can be moved by. A pixel does not differ when its color is between
    /// those of the pixels up to this far from it in the other image, which allows for the smooth
    /// edges of shapes that were drawn at slightly different places.
    pub distance: u8,
}

impl Default for AppearanceTolerance {
    /// Smooth edges can differ, but not the shapes of letters at 72 DPI or more.
    fn default() -> Self {
        Self {
            color: 24,
            distance: 1,
        }
    }
}

/// Where two pages look different.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AppearanceDifference {
    /// The areas around pixels that differ, in pixels from the top left. Pixels near each other
    /// are in one area. Areas can overlap.
    pub areas: Vec<Rect<usize>>,
    /// The number of pixels that differ.
    pub pixels: usize,
    /// Whether the images differ in width or height by more than the pixel that rounding can add.
    pub is_size_changed: bool,
}

impl AppearanceDifference {
    /// Whether nothing differs.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pixels == 0 && !self.is_size_changed
    }
}

/// Two images that are compared.
struct ImagePair<'a> {
    /// The page before.
    before: PageImage<'a>,
    /// The page after.
    after: PageImage<'a>,
    /// What does not count.
    tolerance: AppearanceTolerance,
}

impl AppearanceTolerance {
    /// Compares the pixels of two pages, which should be drawn at the same scale.
    ///
    /// Images of different sizes are compared from their top left corners. What is outside the
    /// smaller one is compared with white, so an empty margin is only a difference in size.
    #[must_use]
    pub fn compare(self, before: &PageImage<'_>, after: &PageImage<'_>) -> AppearanceDifference {
        let pair = ImagePair {
            before: *before,
            after: *after,
            tolerance: self,
        };
        let width = before.width().max(after.width());
        let height = before.height().max(after.height());
        let mut tiles = DifferingTiles::new(width, height);
        for y in 0..height {
            let row = before.row(y);
            if before.width() == after.width() && row == after.row(y) {
                continue;
            }
            for x in 0..width {
                if pair.differs_at(x, y) {
                    tiles.add(x, y);
                }
            }
        }
        AppearanceDifference {
            pixels: tiles.pixels(),
            areas: tiles.into_areas(),
            is_size_changed: before.width().abs_diff(after.width()) > 1
                || before.height().abs_diff(after.height()) > 1,
        }
    }
}

impl ImagePair<'_> {
    /// Whether the pixels at `x` and `y` differ.
    fn differs_at(&self, x: usize, y: usize) -> bool {
        let before = self.before.color(x, y);
        let after = self.after.color(x, y);
        if before == after {
            return false;
        }
        let tolerance = self.tolerance.color;
        let mut components = before.iter().zip(&after);
        if components.all(|(before, after)| before.abs_diff(*after) <= tolerance) {
            return false;
        }
        !self.is_near(before, &self.after, x, y) || !self.is_near(after, &self.before, x, y)
    }

    /// Whether `color` is between those that `image` has around `x` and `y`.
    fn is_near(&self, color: [u8; 3], image: &PageImage<'_>, x: usize, y: usize) -> bool {
        let distance = usize::from(self.tolerance.distance);
        let around = |place: usize| -> RangeInclusive<usize> {
            place.saturating_sub(distance)..=place.saturating_add(distance)
        };
        let mut lowest = [u8::MAX; 3];
        let mut highest = [u8::MIN; 3];
        for y in around(y) {
            for x in around(x) {
                let near = image.color(x, y);
                let extremes = lowest.iter_mut().zip(&mut highest).zip(near);
                for ((lowest, highest), component) in extremes {
                    *lowest = component.min(*lowest);
                    *highest = component.max(*highest);
                }
            }
        }
        let tolerance = self.tolerance.color;
        let mut extremes = lowest.iter().zip(&highest).zip(color);
        extremes.all(|((lowest, highest), component)| {
            let lowest = lowest.saturating_sub(tolerance);
            (lowest..=highest.saturating_add(tolerance)).contains(&component)
        })
    }
}
