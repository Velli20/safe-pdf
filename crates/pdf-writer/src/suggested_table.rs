//! Tables among the text of a page.

use pdf_graphics::rect::Rect;
use pdf_page_content::{PageObject, PageObjectId};

/// The fewest rows that are taken for a table, since a few words can be aligned by chance.
const FEWEST_ROWS: usize = 3;
/// How far apart the centers of text in one row are at most, relative to the font size.
const ROW_TOLERANCE: f32 = 0.4;
/// The least gap between two cells, relative to the font size.
const CELL_GAP: f32 = 1.0;
/// How far apart two rows are at most, relative to the font size.
const ROW_DISTANCE: f32 = 4.0;
/// How far the edges of the cells of a column are apart at most, relative to the font size.
const EDGE_TOLERANCE: f32 = 0.5;
/// How much of the distance between two columns the cells fill at most on average. Those of a page
/// set in columns fill almost all of it.
const MOST_FILLED: f32 = 0.75;

/// Cells next to each other.
pub(crate) struct FoundRow {
    /// The cells, from left to right.
    pub(crate) cells: Vec<FoundCell>,
    /// The largest font size.
    size: f32,
}

/// Text that stands apart from the text beside it.
pub(crate) struct FoundCell {
    /// The objects, from left to right.
    pub(crate) objects: Vec<PageObjectId>,
    /// Their extent.
    pub(crate) bounds: Rect,
    /// The text.
    text: String,
}

/// Rows that form a table.
pub(crate) struct FoundTable {
    /// The rows, from top to bottom.
    pub(crate) rows: Vec<FoundRow>,
}

/// Text of a page with its place.
struct PlacedText<'a> {
    /// The object.
    object: &'a PageObject,
    /// Its extent.
    bounds: Rect,
    /// Its font size.
    size: f32,
}

impl PlacedText<'_> {
    /// The height of its center.
    fn center(&self) -> f32 {
        (self.bounds.top + self.bounds.bottom) / 2.0
    }
}

impl FoundRow {
    /// Divides `texts`, which are beside each other, into cells.
    fn new(mut texts: Vec<PlacedText<'_>>) -> Self {
        texts.sort_by(|one, other| one.bounds.left.total_cmp(&other.bounds.left));
        let size = texts.iter().map(|text| text.size).fold(0.0, f32::max);
        let mut cells: Vec<FoundCell> = Vec::new();
        for PlacedText { object, bounds, .. } in texts {
            let text = object.text().map(|text| text.text()).unwrap_or_default();
            match cells.last_mut() {
                Some(cell) if bounds.left - cell.bounds.right < size * CELL_GAP => {
                    cell.objects.push(object.id);
                    cell.bounds = cell.bounds.union(&bounds);
                    cell.text.push_str(&text);
                }
                _ => cells.push(FoundCell {
                    objects: vec![object.id],
                    bounds,
                    text,
                }),
            }
        }
        Self { cells, size }
    }

    /// Whether `next` can be the row below it in a table.
    fn continues_with(&self, next: &Self) -> bool {
        let is_alike = self.cells.len() == next.cells.len() && self.cells.len() > 1;
        let (Some(own), Some(other)) = (self.cells.first(), next.cells.first()) else {
            return false;
        };
        let distance = own.bounds.top - other.bounds.top;
        if !is_alike || distance > self.size.max(next.size) * ROW_DISTANCE {
            return false;
        }
        let mut pairs = self.cells.iter().zip(&next.cells);
        pairs.all(|(own, other)| {
            own.bounds.left < other.bounds.right && other.bounds.left < own.bounds.right
        })
    }
}

impl FoundTable {
    /// The tables that `objects`, which are on the same page, form. Only those whose cells have
    /// one line each are found.
    pub(crate) fn find_all<'a>(objects: impl Iterator<Item = &'a PageObject>) -> Vec<Self> {
        let texts = objects.filter_map(|object| {
            let text = object.text().filter(|text| text.is_horizontal())?;
            let is_visible = text.glyphs.iter().any(|glyph| glyph.is_visible());
            Some(PlacedText {
                bounds: object.bounds.filter(|_| is_visible)?,
                size: object.font_size()?,
                object,
            })
        });
        let mut texts: Vec<_> = texts.collect();
        texts.sort_by(|one, other| other.center().total_cmp(&one.center()));

        let mut rows: Vec<Vec<PlacedText<'a>>> = Vec::new();
        for text in texts {
            match rows.last_mut() {
                Some(row)
                    if row.first().is_some_and(|first| {
                        first.center() - text.center() < first.size * ROW_TOLERANCE
                    }) =>
                {
                    row.push(text);
                }
                _ => rows.push(vec![text]),
            }
        }
        let mut tables = Vec::new();
        let mut open: Vec<FoundRow> = Vec::new();
        for row in rows.into_iter().map(FoundRow::new) {
            if !open.last().is_some_and(|last| last.continues_with(&row)) {
                tables.push(Self {
                    rows: std::mem::take(&mut open),
                });
            }
            open.push(row);
        }
        tables.push(Self { rows: open });
        tables.retain(Self::is_table);
        tables
    }

    /// Whether the rows are those of a table rather than text in columns or a list.
    fn is_table(&self) -> bool {
        if self.rows.len() < FEWEST_ROWS || self.is_list() {
            return false;
        }
        let columns = self.rows.first().map_or(0, |row| row.cells.len());
        (0..columns).all(|column| self.is_aligned(column)) && self.is_sparse()
    }

    /// Whether the first column only has the bullets or numbers of a list.
    fn is_list(&self) -> bool {
        let first = self.rows.iter().filter_map(|row| row.cells.first());
        let mut labels = first.map(|cell| cell.text.trim());
        labels.all(|label| {
            let has_word = label.chars().filter(|one| one.is_alphanumeric()).count() > 3;
            !has_word && !label.ends_with(|last: char| last.is_alphanumeric())
        })
    }

    /// Whether the cells of `column` below the first one share an edge or their center.
    fn is_aligned(&self, column: usize) -> bool {
        let rows = self.rows.iter().skip(1);
        let cells = || {
            let cells = rows.clone().filter_map(|row| row.cells.get(column));
            cells.map(|cell| cell.bounds)
        };
        let size = self.rows.iter().map(|row| row.size).fold(0.0, f32::max);
        let is_shared = |edge: fn(Rect) -> f32| {
            let least = cells().map(edge).fold(f32::INFINITY, f32::min);
            let greatest = cells().map(edge).fold(f32::NEG_INFINITY, f32::max);
            greatest - least <= size * EDGE_TOLERANCE
        };
        is_shared(|cell| cell.left)
            || is_shared(|cell| cell.right)
            || is_shared(|cell| (cell.left + cell.right) / 2.0)
    }

    /// Whether the cells leave space before the next column.
    fn is_sparse(&self) -> bool {
        let pairs = self
            .rows
            .iter()
            .flat_map(|row| row.cells.iter().zip(row.cells.iter().skip(1)));
        let (mut filled, mut distance) = (0.0, 0.0);
        for (cell, next) in pairs {
            filled += cell.bounds.width();
            distance += next.bounds.left - cell.bounds.left;
        }
        filled <= distance * MOST_FILLED
    }

    /// The extent of all cells.
    pub(crate) fn bounds(&self) -> Option<Rect> {
        let cells = self.rows.iter().flat_map(|row| &row.cells);
        cells
            .map(|cell| cell.bounds)
            .reduce(|all, cell| all.union(&cell))
    }
}
