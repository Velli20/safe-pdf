//! What the rows of a paragraph tell about its spaces and about how wide its rows can be.

use pdf_page_content::{ParagraphCharacter, ParagraphText};
use unicode_linebreak::linebreaks;

use crate::paragraph_edit::{ReadingDirection, RowArea};

/// The width of a space where a paragraph has none, in fractions of the font size.
const USUAL_SPACE: f32 = 0.25;
/// How narrow the spaces of justified text can get, in fractions of their usual width.
const NARROWEST: f32 = 0.5;
/// How much room a row has left at least when it ends early, in fractions of the font size.
const EARLY: f32 = 1.0;
/// How far a row stays from the width at which the next word would fit, in points.
const CLEARANCE: f32 = 0.1;

/// The spaces of the rows of a paragraph.
pub(crate) trait RowSpaces {
    /// The usual width of the spaces between words, which that of the last row tells best, since
    /// they are not widened there.
    fn natural_space(&self) -> f32;

    /// The median width of the spaces in the row with this `index`.
    fn usual_space(&self, index: usize) -> Option<f32>;

    /// How narrow the spaces of justified rows are at most, in fractions of the usual width.
    fn narrowest_space(&self) -> f32;

    /// Whether each row ends although the first word of the next one would easily fit on it, so that
    /// the line was broken there on purpose. Rows are compared by their ends if they are set against
    /// their start, and else by their widths.
    fn early_ends(&self, is_against_start: bool) -> Vec<bool>;

    /// Where rows that are set against their start end at most, in the direction of reading: each row
    /// could have the first word of the next one otherwise, unless `early_ends` tells that it ends
    /// early. Infinite when no row tells.
    fn largest_end(&self, early_ends: &[bool]) -> f32;

    /// The width of the text at the start of the row with this `index` that cannot be divided.
    fn first_word_width(&self, index: usize) -> Option<f32>;
}

impl RowSpaces for ParagraphText {
    fn natural_space(&self) -> f32 {
        let size = self.rows.first().map_or(0.0, |row| row.size);
        let rows = 0..self.rows.len();
        let usual = rows.rev().find_map(|row| self.usual_space(row));
        usual.unwrap_or(USUAL_SPACE * size)
    }

    fn usual_space(&self, index: usize) -> Option<f32> {
        let text = self.row_text(index)?;
        let order = self.visual_order(index).into_iter();
        let shown = order.filter(|position| text.contains(position));
        let characters: Vec<_> = shown
            .filter_map(|position| self.characters.get(position))
            .collect();
        let words = characters.split(|found| found.character.is_whitespace());
        // Several spaces in a row have nothing between them.
        let words: Vec<_> = words
            .filter_map(|word| {
                let glyph = |found: &&ParagraphCharacter| found.glyph;
                let first = word.iter().find_map(glyph)?;
                Some(first.start.x..word.iter().rev().find_map(glyph)?.end.x)
            })
            .collect();
        let spaces = words
            .array_windows()
            .map(|[word, next]| next.start - word.end);
        let mut widths: Vec<_> = spaces.filter(|width| *width > 0.0).collect();
        widths.sort_by(f32::total_cmp);
        widths.get(widths.len() / 2).copied()
    }

    fn narrowest_space(&self) -> f32 {
        let rows = 0..self.rows.len();
        let narrowest = rows
            .filter_map(|row| self.usual_space(row))
            .reduce(f32::min);
        let share = narrowest.map_or(1.0, |narrowest| narrowest / self.natural_space());
        share.clamp(NARROWEST, 1.0)
    }

    fn early_ends(&self, is_against_start: bool) -> Vec<bool> {
        let rows = 0..self.rows.len();
        let lengths = rows.map(|index| {
            let RowArea { start, end } = self.row_area(index)?;
            Some(if is_against_start { end } else { end - start })
        });
        let lengths: Vec<Option<f32>> = lengths.collect();
        let longest = lengths.iter().flatten().copied();
        let longest = longest.fold(f32::NEG_INFINITY, f32::max);
        let space = self.natural_space();
        let rows = self.rows.iter().zip(&lengths).zip(1..);
        rows.map(|((row, length), next)| {
            let Some((length, word)) = length.zip(self.first_word_width(next)) else {
                return false;
            };
            !row.is_hyphenated && length + space + word + EARLY * row.size < longest
        })
        .collect()
    }

    fn largest_end(&self, early_ends: &[bool]) -> f32 {
        let space = self.natural_space();
        let rows = early_ends.iter().enumerate();
        let filled = rows.filter(|(_, ends_early)| !**ends_early);
        let ends = filled.filter_map(|(index, _)| {
            let next = self.first_word_width(index.checked_add(1)?)?;
            Some(self.row_area(index)?.end + space + next - CLEARANCE)
        });
        ends.fold(f32::INFINITY, f32::min)
    }

    fn first_word_width(&self, index: usize) -> Option<f32> {
        let characters = self.characters.get(self.row_text(index)?)?;
        let text: String = characters.iter().map(|found| found.character).collect();
        let (end, _) = linebreaks(&text).next()?;
        let count = text.get(..end)?.trim_end().chars().count();
        let word = characters.get(..count)?.iter();
        let glyphs = word.filter_map(|found| found.glyph);
        let sides = glyphs.flat_map(|glyph| [glyph.start.x, glyph.end.x]);
        let left = sides.clone().reduce(f32::min)?;
        Some(sides.reduce(f32::max)? - left)
    }
}
