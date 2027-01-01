//! Matching pages by how they look.

use pdf_graphics::PageImage;

use crate::anchors::WordPair;

/// The number of cells along each edge.
const EDGE_CELLS: usize = 32;
/// The number of cells of a page.
const CELLS: usize = EDGE_CELLS * EDGE_CELLS;
/// The most pairs of pages that are compared.
const MOST_PAIRS: usize = 250_000;
/// The largest sum of differences for which pages are rather paired than returned as removed and
/// added: 16 of 255 levels for each cell.
const LARGEST_DIFFERENCE: u32 = 16 * 32 * 32;

/// How a page looks from afar: the brightness of its parts.
///
/// It serves to recognize pages without text. A small image of the page is enough, such as 100
/// pixels wide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageLook {
    /// The brightness of the cells, row by row.
    cells: Box<[u8; CELLS]>,
}

/// The sum of the brightness of the pixels in a cell.
#[derive(Clone, Copy, Default)]
struct CellSum {
    /// The sum.
    brightness: u64,
    /// The number of pixels.
    pixels: u64,
}

impl PageLook {
    /// The look of the page that `image` shows. The size of the page is not part of it.
    #[must_use]
    pub fn new(image: &PageImage<'_>) -> Self {
        let mut sums = [CellSum::default(); CELLS];
        let cell = |place: usize, length: usize| {
            let cell = place.saturating_mul(EDGE_CELLS).checked_div(length);
            cell.unwrap_or_default()
        };
        for y in 0..image.height() {
            let row = cell(y, image.height()).saturating_mul(EDGE_CELLS);
            for (x, pixel) in image.row(y).iter().enumerate() {
                let index = row.saturating_add(cell(x, image.width()));
                if let Some(sum) = sums.get_mut(index) {
                    let [red, green, blue] = PageImage::on_white(*pixel).map(u64::from);
                    let brightness = red.saturating_add(green).saturating_add(blue);
                    sum.brightness = sum.brightness.saturating_add(brightness);
                    sum.pixels = sum.pixels.saturating_add(3);
                }
            }
        }
        let cells = sums.map(|sum| {
            let mean = sum.brightness.checked_div(sum.pixels).unwrap_or(255);
            u8::try_from(mean).unwrap_or(u8::MAX)
        });
        Self {
            cells: Box::new(cells),
        }
    }

    /// The sum of the differences between the cells of two looks.
    fn difference(&self, other: &Self) -> u32 {
        let cells = self.cells.iter().zip(other.cells.iter());
        cells
            .map(|(cell, other)| u32::from(cell.abs_diff(*other)))
            .sum()
    }
}

/// What to do with the last of some pages.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LookStep {
    /// Both belong together.
    Pair,
    /// The one before has no counterpart.
    Remove,
    /// The one after has no counterpart.
    Add,
}

/// Pages in the same order whose looks differ least.
pub(crate) struct LookAlignment {
    /// The best last step for each number of pages before, and of those after within a row.
    steps: Vec<Vec<LookStep>>,
}

impl LookAlignment {
    /// Aligns the pages; `None` when there are too many.
    pub(crate) fn new(before: &[PageLook], after: &[PageLook]) -> Option<Self> {
        if before.len().saturating_mul(after.len()) > MOST_PAIRS {
            return None;
        }
        let missing = LARGEST_DIFFERENCE / 2;
        let mut costs = vec![0_u32];
        for _ in after {
            let last = costs.last().copied().unwrap_or_default();
            costs.push(last.saturating_add(missing));
        }
        let mut steps = vec![vec![LookStep::Add; costs.len()]];
        for page in before {
            let first = costs.first().copied().unwrap_or_default();
            let mut row = vec![first.saturating_add(missing)];
            let mut row_steps = vec![LookStep::Remove];
            for (other, above) in after.iter().zip(costs.array_windows()) {
                let [diagonal, above] = *above;
                let left = row.last().copied().unwrap_or_default();
                let paired = diagonal.saturating_add(page.difference(other));
                let removed = above.saturating_add(missing);
                let added = left.saturating_add(missing);
                let cost = paired.min(removed).min(added);
                row.push(cost);
                row_steps.push(match cost {
                    _ if cost == paired => LookStep::Pair,
                    _ if cost == removed => LookStep::Remove,
                    _ => LookStep::Add,
                });
            }
            costs = row;
            steps.push(row_steps);
        }
        Some(Self { steps })
    }

    /// The indices of pages that belong together.
    pub(crate) fn pairs(&self) -> Vec<WordPair> {
        let mut pairs = Vec::new();
        let mut before = self.steps.len().saturating_sub(1);
        let mut after = self.steps.first().map_or(0, Vec::len).saturating_sub(1);
        while before > 0 || after > 0 {
            let row = self.steps.get(before);
            let Some(step) = row.and_then(|row| row.get(after)) else {
                break;
            };
            if *step != LookStep::Add {
                before = before.saturating_sub(1);
            }
            if *step != LookStep::Remove {
                after = after.saturating_sub(1);
            }
            if *step == LookStep::Pair {
                pairs.push(WordPair { before, after });
            }
        }
        pairs.reverse();
        pairs
    }
}
