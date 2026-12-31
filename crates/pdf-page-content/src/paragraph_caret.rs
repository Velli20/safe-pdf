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

/// A caret before a character that is read from right to left is on its right side. Where the
/// direction changes, a place in the text has two sides: the caret is at the character after it, or
/// at the end of a row at the last one.
impl ParagraphText {
    /// The line that shows a caret at `position`; `None` when the row does not have that place.
    ///
    /// A glyph that shows several characters, as a ligature, is divided evenly between them.
    #[must_use]
    pub fn caret(&self, position: CaretPosition) -> Option<Caret> {
        let row = self.rows.get(position.row)?;
        let x = self.caret_offset(position)?;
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
            let x = self.caret_offset(CaretPosition {
                row: index,
                character: *character,
            });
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

    /// The areas of the characters `range` in page space, for each row that has some of them. There
    /// are several in a row where text of the other direction is between them.
    #[must_use]
    pub fn selected_areas(&self, range: Range<usize>) -> Vec<Quad> {
        let rows = self.rows.iter().enumerate();
        let areas = rows.flat_map(|(index, row)| {
            let order = self.visual_order(index);
            let is_selected = |character: &usize| range.contains(character);
            let parts = order.chunk_by(|a, b| is_selected(a) == is_selected(b));
            let selected = parts.filter(|part| part.first().is_some_and(is_selected));
            let extents = selected.filter_map(|part| {
                let extents = part
                    .iter()
                    .filter_map(|it| self.character_extent(index, *it));
                extents.reduce(|all, extent| RowExtent {
                    start: all.start.min(extent.start),
                    end: all.end.max(extent.end),
                })
            });
            let extents: Vec<_> = extents.collect();
            extents.into_iter().map(|extent| row.area(extent))
        });
        areas.map(|area| self.frame.quad(area)).collect()
    }

    /// How far along its row the caret at `position` is.
    fn caret_offset(&self, position: CaretPosition) -> Option<f32> {
        let CaretPosition { row, character } = position;
        let is_at_end = character == self.rows.get(row)?.characters.end;
        let beside = if is_at_end {
            character.checked_sub(1)?
        } else {
            character
        };
        let extent = self.character_extent(row, beside)?;
        // Text ends on the side it is read towards.
        let is_on_right = self.characters.get(beside)?.is_right_to_left() != is_at_end;
        Some(if is_on_right {
            extent.end
        } else {
            extent.start
        })
    }

    /// Where the character with this `index` starts and ends in the row with the index `row`.
    fn character_extent(&self, row: usize, index: usize) -> Option<RowExtent> {
        if !self.rows.get(row)?.characters.contains(&index) {
            return None;
        }
        let next = index.checked_add(1)?;
        let found = self.characters.get(index)?;
        let Some(glyph) = found.glyph else {
            return self.gap_extent(row, index);
        };
        // Those that the same glyph shows.
        let shown = self.whole_glyphs(&(index..next));
        let count = f32::from(u16::try_from(shown.len()).ok()?);
        let before = if found.is_right_to_left() {
            shown.end.checked_sub(next)?
        } else {
            index.checked_sub(shown.start)?
        };
        let before = f32::from(u16::try_from(before).ok()?);
        let edge = |before: f32| glyph.start.lerp(glyph.end, before / count).x;
        Some(RowExtent {
            start: edge(before),
            end: edge(before + 1.0),
        })
    }

    /// Where the space with this `index`, which no glyph shows, starts and ends in the row with the
    /// index `row`.
    fn gap_extent(&self, row: usize, index: usize) -> Option<RowExtent> {
        let order = self.visual_order(row);
        let place = order.iter().position(|character| *character == index)?;
        let (before, after) = order.split_at_checked(place)?;
        let glyph = |character: &usize| self.characters.get(*character)?.glyph;
        let start = before.iter().rev().find_map(glyph).map(|glyph| glyph.end.x);
        let end = after.iter().find_map(glyph).map(|glyph| glyph.start.x);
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
