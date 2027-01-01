//! Dark and light parts of a page.

use pdf_graphics::PageImage;

/// The longest edge that is looked at, in cells. Larger images are reduced to it, which still
/// shows a slope of a twentieth of a degree across a page.
const LONGEST_EDGE: usize = 1200;
/// The least difference between the averages of ink and paper, of 255.
const LEAST_CONTRAST: f64 = 24.0;

/// A page image, reduced to cells that are either ink or paper.
pub(crate) struct Ink {
    /// The number of cells in a row.
    pub(crate) width: usize,
    /// The rows from the top, one after the other.
    cells: Vec<bool>,
}

impl Ink {
    /// Divides the cells of `image` at the brightness that separates them best. `None` when it
    /// shows nothing.
    pub(crate) fn of(image: &PageImage<'_>) -> Option<Self> {
        let edge = image.width().max(image.height());
        let scale = edge.div_ceil(LONGEST_EDGE).max(1);
        let width = image.width().div_ceil(scale);
        let mut brightness =
            Vec::with_capacity(width.saturating_mul(image.height().div_ceil(scale)));
        for top in (0..image.height()).step_by(scale) {
            let mut sums = vec![CellSum::default(); width];
            for y in top..top.saturating_add(scale) {
                for (sum, pixels) in sums.iter_mut().zip(image.row(y).chunks(scale)) {
                    sum.add(pixels);
                }
            }
            brightness.extend(sums.iter().map(CellSum::average));
        }
        let darkest_paper = Histogram::of(&brightness).division()?;
        Some(Self {
            width,
            cells: brightness
                .into_iter()
                .map(|brightness| brightness < darkest_paper)
                .collect(),
        })
    }

    /// The rows from the top.
    pub(crate) fn rows(&self) -> impl Iterator<Item = &[bool]> {
        self.cells.chunks(self.width.max(1))
    }
}

/// The brightness of the pixels of a cell.
#[derive(Clone, Default)]
struct CellSum {
    /// Of all components together.
    sum: u64,
    /// The number of components.
    count: u64,
}

impl CellSum {
    /// Adds `pixels`.
    fn add(&mut self, pixels: &[[u8; 4]]) {
        for component in pixels.iter().flat_map(|pixel| PageImage::on_white(*pixel)) {
            self.sum = self.sum.saturating_add(u64::from(component));
            self.count = self.count.saturating_add(1);
        }
    }

    /// The average brightness.
    fn average(&self) -> u8 {
        let average = self.sum.checked_div(self.count);
        average
            .and_then(|average| u8::try_from(average).ok())
            .unwrap_or(u8::MAX)
    }
}

/// How many cells have each brightness.
struct Histogram([u32; 256]);

impl Histogram {
    /// Counts `cells`.
    fn of(cells: &[u8]) -> Self {
        let mut counts = [0_u32; 256];
        for cell in cells {
            if let Some(count) = counts.get_mut(usize::from(*cell)) {
                *count = count.saturating_add(1);
            }
        }
        Self(counts)
    }

    /// The brightness from which on cells are paper: the one for which the averages of both sides
    /// are furthest apart, weighted by their sizes. `None` when they are nearly the same.
    fn division(&self) -> Option<u8> {
        let levels = || (0..=u8::MAX).zip(self.0.iter().copied().map(f64::from));
        let total: f64 = levels().map(|(_, count)| count).sum();
        let total_sum: f64 = levels()
            .map(|(level, count)| f64::from(level) * count)
            .sum();

        let mut best = None;
        let mut best_separation = 0.0;
        let mut dark = 0.0;
        let mut dark_sum = 0.0;
        for (level, count) in levels() {
            let light = total - dark;
            if dark > 0.0 && light > 0.0 {
                let contrast = (total_sum - dark_sum) / light - dark_sum / dark;
                let separation = dark * light * contrast * contrast;
                if contrast >= LEAST_CONTRAST && separation > best_separation {
                    best_separation = separation;
                    best = Some(level);
                }
            }
            dark += count;
            dark_sum += f64::from(level) * count;
        }
        best
    }
}
