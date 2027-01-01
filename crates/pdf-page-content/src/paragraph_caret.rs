//! Where a caret goes in a paragraph, and which areas a selection covers.

use std::ops::Range;

use pdf_graphics::{point::Point, quad::Quad, rect::Rect};
use unicode_script::{Script, UnicodeScript};

use crate::paragraph_text::{ParagraphRow, ParagraphText, RowExtent};

/// A place between the characters of a [`ParagraphText`].
///
/// The row tells the end of one from the start of the next, which are the same place in the text
/// when no space joins them, as after a hyphen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaretPosition {
    /// The index of the row.
    pub row: usize,
    /// The index of the character after the caret, or that after the last one of the row.
    pub character: usize,
}

/// The line that shows a [`CaretPosition`], in page space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Caret {
    /// Its end on the ascender side of the text.
    pub start: Point,
    /// Its end on the descender side.
    pub end: Point,
}

/// Text that is read from right to left has its characters in the order of the paragraph, so a
/// caret before a character is on the side where the frame starts, not where reading does.
impl ParagraphText {
    /// The line that shows a caret at `position`; `None` when the row does not have that place.
    ///
    /// A glyph that shows several characters, as a ligature, is divided evenly between them.
    #[must_use]
    pub fn caret(&self, position: CaretPosition) -> Option<Caret> {
        let row = self.rows.get(position.row)?;
        let x = self.caret_offset(row, position.character)?;
        let [start, _, _, end] = self
            .frame
            .quad(row.area(RowExtent { start: x, end: x }))
            .corners;
        Some(Caret { start, end })
    }

    /// The caret position nearest to `point` in page space, on the row nearest to it. Accents that
    /// are characters of their own are not divided from their letter.
    #[must_use]
    pub fn caret_at(&self, point: Point) -> Option<CaretPosition> {
        let point = self.frame.transform().map_point(point);
        let rows = self.rows.iter().enumerate();
        let (index, row) = rows.min_by(|(_, row), (_, other)| {
            let by_distance = row.distance(point.y).total_cmp(&other.distance(point.y));
            // Rows that are set tightly overlap.
            by_distance.then_with(|| {
                let (row, other) = (row.baseline - point.y, other.baseline - point.y);
                row.abs().total_cmp(&other.abs())
            })
        })?;
        let Range { start, end } = row.characters;
        let distance = |character: &usize| {
            let x = self.caret_offset(row, *character);
            x.map_or(f32::INFINITY, |x| (x - point.x).abs())
        };
        let character = (start..=end)
            .filter(|character| *character == start || !self.is_mark(*character, row))
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))?;
        Some(CaretPosition {
            row: index,
            character,
        })
    }

    /// The areas of the characters `range` in page space, one for each row that has some of them.
    #[must_use]
    pub fn selected_areas(&self, range: Range<usize>) -> Vec<Quad> {
        let rows = self.rows.iter();
        rows.filter_map(|row| {
            let start = range.start.max(row.characters.start);
            let end = range.end.min(row.characters.end);
            let extents = (start..end).filter_map(|index| self.character_extent(row, index));
            let extent = extents.reduce(|all, extent| RowExtent {
                start: all.start.min(extent.start),
                end: all.end.max(extent.end),
            })?;
            Some(self.frame.quad(row.area(extent)))
        })
        .collect()
    }

    /// How far along `row` the caret before the character with this `index` is, or the one at the
    /// end of the row.
    fn caret_offset(&self, row: &ParagraphRow, index: usize) -> Option<f32> {
        if index == row.characters.end {
            let last = index.checked_sub(1)?;
            return Some(self.character_extent(row, last)?.end);
        }
        Some(self.character_extent(row, index)?.start)
    }

    /// Where the character of `row` with this `index` starts and ends.
    fn character_extent(&self, row: &ParagraphRow, index: usize) -> Option<RowExtent> {
        if !row.characters.contains(&index) {
            return None;
        }
        let next = index.checked_add(1)?;
        let Some(glyph) = self.characters.get(index)?.glyph else {
            return self.gap_extent(row, index..next);
        };
        // Those that the same glyph shows.
        let shown = self.whole_glyphs(&(index..next));
        let count = f32::from(u16::try_from(shown.len()).ok()?);
        let edge = |index: usize| {
            let before = u16::try_from(index.checked_sub(shown.start)?).ok()?;
            Some(glyph.start.lerp(glyph.end, f32::from(before) / count).x)
        };
        Some(RowExtent {
            start: edge(index)?,
            end: edge(next)?,
        })
    }

    /// Where the space `gap` of `row`, which no glyph shows, starts and ends.
    fn gap_extent(&self, row: &ParagraphRow, gap: Range<usize>) -> Option<RowExtent> {
        let before = self.characters.get(row.characters.start..gap.start)?;
        let after = self.characters.get(gap.end..row.characters.end)?;
        let before = before.iter().rev().find_map(|found| found.glyph);
        let after = after.iter().find_map(|found| found.glyph);
        let start = before.map(|glyph| glyph.end.x);
        let end = after.map(|glyph| glyph.start.x);
        Some(RowExtent {
            start: start.or(end)?,
            end: end.or(start)?,
        })
    }

    /// Whether the character of `row` with this `index` belongs to the one before it, as an accent.
    fn is_mark(&self, index: usize, row: &ParagraphRow) -> bool {
        let found = self.characters.get(index);
        index < row.characters.end
            && found.is_some_and(|found| found.character.script() == Script::Inherited)
    }
}

impl ParagraphRow {
    /// The rectangle over its whole height with this `extent` along it, in the frame.
    fn area(&self, extent: RowExtent) -> Rect {
        Rect {
            left: extent.start,
            top: self.top,
            right: extent.end,
            bottom: self.bottom,
        }
    }

    /// How far `y` in the frame is above or below it; zero within it.
    fn distance(&self, y: f32) -> f32 {
        (self.top - y).max(y - self.bottom).max(0.0)
    }
}
