//! Grouping pixels that differ into areas.

use pdf_graphics::rect::Rect;

/// The number of pixels along each edge of a tile.
const TILE_EDGE: usize = 16;

/// Pixels that differ, collected in square tiles.
pub(crate) struct DifferingTiles {
    /// The number of tiles in a row.
    columns: usize,
    /// The extent of the pixels in each tile, row by row; `None` in those without any.
    tiles: Vec<Option<Rect<usize>>>,
    /// The number of pixels.
    pixels: usize,
}

impl DifferingTiles {
    /// Starts without pixels in an image of this size.
    pub(crate) fn new(width: usize, height: usize) -> Self {
        let columns = width.div_ceil(TILE_EDGE);
        let rows = height.div_ceil(TILE_EDGE);
        Self {
            columns,
            tiles: vec![None; columns.saturating_mul(rows)],
            pixels: 0,
        }
    }

    /// The number of pixels.
    pub(crate) fn pixels(&self) -> usize {
        self.pixels
    }

    /// Adds the pixel at `x` and `y`.
    pub(crate) fn add(&mut self, x: usize, y: usize) {
        let index = (y / TILE_EDGE)
            .saturating_mul(self.columns)
            .saturating_add(x / TILE_EDGE);
        let Some(tile) = self.tiles.get_mut(index) else {
            return;
        };
        self.pixels = self.pixels.saturating_add(1);
        let pixel = Rect {
            left: x,
            top: y,
            right: x.saturating_add(1),
            bottom: y.saturating_add(1),
        };
        *tile = Some(match tile {
            Some(tile) => enclosing(tile, &pixel),
            None => pixel,
        });
    }

    /// The extents of the pixels in tiles that touch each other, from the top to the bottom.
    pub(crate) fn into_areas(mut self) -> Vec<Rect<usize>> {
        let mut areas = Vec::new();
        for start in 0..self.tiles.len() {
            let Some(mut area) = self.tiles.get_mut(start).and_then(Option::take) else {
                continue;
            };
            let mut open = vec![start];
            while let Some(index) = open.pop() {
                for neighbor in self.neighbors(index) {
                    if let Some(tile) = self.tiles.get_mut(neighbor).and_then(Option::take) {
                        area = enclosing(&area, &tile);
                        open.push(neighbor);
                    }
                }
            }
            areas.push(area);
        }
        areas
    }

    /// The indices of the tiles around the one at `index`, and of that itself.
    fn neighbors(&self, index: usize) -> Vec<usize> {
        let row = index.checked_div(self.columns).unwrap_or_default();
        let column = index.checked_rem(self.columns).unwrap_or_default();
        let last = self.columns.saturating_sub(1);
        let columns = column.saturating_sub(1)..=column.saturating_add(1).min(last);
        let rows = row.saturating_sub(1)..=row.saturating_add(1);
        rows.flat_map(|row| {
            let start = row.saturating_mul(self.columns);
            columns
                .clone()
                .map(move |column| start.saturating_add(column))
        })
        .collect()
    }
}

/// The smallest rectangle around both.
fn enclosing(area: &Rect<usize>, other: &Rect<usize>) -> Rect<usize> {
    Rect {
        left: area.left.min(other.left),
        top: area.top.min(other.top),
        right: area.right.max(other.right),
        bottom: area.bottom.max(other.bottom),
    }
}
