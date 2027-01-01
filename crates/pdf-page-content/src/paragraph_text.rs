//! The text of a paragraph, with the places of its glyphs.

use std::ops::Range;

use pdf_graphics::{LineFrame, point::Point, rect::Rect};
use unicode_bidi::Level;
use unicode_script::{Script, UnicodeScript};

use crate::{
    ligature::Ligature,
    page_content::PageContent,
    page_object::PageObjectId,
    text_line::{GlyphPosition, TextSpan},
    text_paragraph::TextParagraph,
    text_query::{SearchedCharacter, is_hyphen},
};

/// How far a glyph can start before the one it follows, in fractions of the font size. Text that
/// is drawn twice starts again.
const DEEPEST_RETURN: f32 = 0.05;

/// The text of a [`TextParagraph`] as one run of characters.
///
/// Positions are in the [`frame`](Self::frame), in which x grows along the rows and y towards the
/// next one, in points. It grows to the right also in text that is read from right to left.
#[derive(Debug, Clone)]
pub struct ParagraphText {
    /// The coordinate system of the positions.
    pub frame: LineFrame,
    /// Whether most of it is read from right to left, so that its rows start on the right.
    pub is_right_to_left: bool,
    /// The characters of all rows in the order they are read in, with the letters that ligatures stand for. Rows are joined by a
    /// space, unless one ends with a space or a hyphen or the script has no spaces between words.
    pub characters: Vec<ParagraphCharacter>,
    /// The rows, from the first to the last.
    pub rows: Vec<ParagraphRow>,
    /// The index of the first character after the list marker and the space that follows it.
    pub text_start: usize,
}

/// A character of a paragraph.
#[derive(Debug, Clone)]
pub struct ParagraphCharacter {
    /// The character. A glyph with unknown meaning is U+FFFD.
    pub character: char,
    /// The glyph that shows it; `None` for a space that is only a gap or joins two rows.
    pub glyph: Option<PlacedGlyph>,
    /// Whether it is a hyphen that seems to divide a word at the end of a row.
    divides_word: bool,
    /// How deeply the text around it is embedded in text of the other direction. It is odd for text
    /// that is read from right to left.
    level: Level,
    /// Where it is among the lines of the page; `None` for a space between two of them.
    source: Option<LinePlace>,
}

/// The place of a character among the lines of a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LinePlace {
    /// The index of the line.
    line: usize,
    /// The index among its characters.
    character: usize,
}

/// A glyph and where it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedGlyph {
    /// Which one it is.
    pub position: GlyphPosition,
    /// Where it starts on its baseline.
    pub start: Point,
    /// Where it ends, with the spacing after it.
    pub end: Point,
}

/// A row of a paragraph.
#[derive(Debug, Clone)]
pub struct ParagraphRow {
    /// Its characters, without the space that joins it to the next row.
    pub characters: Range<usize>,
    /// How far across the rows the baseline is.
    pub baseline: f32,
    /// How far across the rows the ascender side of its text is.
    pub top: f32,
    /// How far across the rows the descender side is.
    pub bottom: f32,
    /// The font size of most of the text, in points on the page.
    pub size: f32,
    /// Whether it ends with a hyphen that seems to divide a word.
    pub is_hyphenated: bool,
}

/// Where the visible text of a row starts and ends, along the row and whichever way it is read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RowExtent {
    /// The start, which is the end on the left.
    pub start: f32,
    /// The end on the right, with the spacing after the last glyph.
    pub end: f32,
}

impl ParagraphText {
    /// The text of the characters.
    #[must_use]
    pub fn text(&self) -> String {
        self.characters
            .iter()
            .map(|found| found.character)
            .collect()
    }

    /// The text of the characters `range`; `None` when the paragraph does not have them.
    #[must_use]
    pub fn text_in(&self, range: Range<usize>) -> Option<String> {
        let characters = self.characters.get(range)?;
        Some(characters.iter().map(|found| found.character).collect())
    }

    /// The objects that show it, some more than once.
    pub fn objects(&self) -> impl Iterator<Item = PageObjectId> {
        let glyphs = self.characters.iter().filter_map(|found| found.glyph);
        glyphs.map(|glyph| glyph.position.object)
    }

    /// The characters `range` with those that share a glyph with them, as in a ligature. An empty
    /// range within a glyph becomes all of its characters.
    #[must_use]
    pub fn whole_glyphs(&self, range: &Range<usize>) -> Range<usize> {
        let glyph_at = |index: usize| Some(self.characters.get(index)?.glyph?.position);
        GlyphPosition::extend(range, glyph_at)
    }

    /// The glyph that new text in place of the characters `range` should look like: the first of
    /// them, or else one next to them.
    #[must_use]
    pub fn model_for(&self, range: &Range<usize>) -> Option<PlacedGlyph> {
        let glyph = |found: &ParagraphCharacter| found.glyph;
        let replaced = self.characters.get(range.clone())?;
        let before = self.characters.get(..range.start)?;
        let next = self.characters.get(range.end..)?.iter().find_map(glyph);
        // Text at the start of a row belongs to that row, not to the one before.
        let mut rows = self.rows.iter();
        let starts_row = range.start == self.text_start
            || rows.any(|row| !row.characters.is_empty() && row.characters.start == range.start);
        replaced
            .iter()
            .find_map(glyph)
            .or_else(|| next.filter(|_| starts_row))
            .or_else(|| before.iter().rev().find_map(glyph))
            .or(next)
    }

    /// The characters of the row with this `index` that are not part of the list marker.
    #[must_use]
    pub fn row_text(&self, index: usize) -> Option<Range<usize>> {
        let ParagraphRow { characters, .. } = self.rows.get(index)?;
        Some(characters.start.max(self.text_start)..characters.end)
    }

    /// Where those characters are; `None` when none of them is visible.
    #[must_use]
    pub fn row_extent(&self, index: usize) -> Option<RowExtent> {
        let text = self.row_text(index)?;
        let order = self.visual_order(index).into_iter();
        let mut visible = order
            .filter(|position| text.contains(position))
            .filter_map(|position| self.characters.get(position)?.visible_glyph());
        let first = visible.next()?;
        Some(RowExtent {
            start: first.start.x,
            end: visible.next_back().unwrap_or(first).end.x,
        })
    }

    /// Whether glyphs of a row are drawn over others of it, as to look bold.
    #[must_use]
    pub fn is_drawn_twice(&self) -> bool {
        self.rows.iter().enumerate().any(|(index, row)| {
            let order = self.visual_order(index).into_iter();
            let characters = order.filter_map(|position| self.characters.get(position));
            let visible: Vec<_> = characters
                .filter(|found| found.visible_glyph().is_some())
                .collect();
            let mut neighbors = visible.array_windows();
            neighbors.any(|[found, next]| found.is_repeated_by(next, DEEPEST_RETURN * row.size))
        })
    }

    /// The characters that `span` stands for; `None` when some are not in the paragraph.
    fn characters_of(&self, span: &TextSpan) -> Option<Range<usize>> {
        let is_at = |found: &ParagraphCharacter, character| {
            let line = span.line;
            found.source == Some(LinePlace { line, character })
        };
        let Range { start, end } = span.characters;
        let last = end.checked_sub(1)?;
        let mut characters = self.characters.iter();
        let first = characters.position(|found| is_at(found, start))?;
        // A ligature became several characters.
        let mut characters = self.characters.iter();
        let last = characters.rposition(|found| is_at(found, last))?;
        Some(first..last.saturating_add(1))
    }

    /// Appends the characters of the line with this `index` among those of `content`.
    fn add_line(&mut self, content: &PageContent, index: usize) {
        let Some(line) = content.lines.get(index) else {
            return;
        };
        let level = self.base_level();
        for (character, found) in line.characters.iter().enumerate() {
            let glyph = found
                .glyph
                .and_then(|position| PlacedGlyph::new(content, position, &self.frame));
            let source = Some(LinePlace {
                line: index,
                character,
            });
            let letters = Ligature(found.character).letters();
            self.characters
                .extend(letters.map(|character| ParagraphCharacter {
                    character,
                    glyph,
                    divides_word: false,
                    level,
                    source,
                }));
        }
    }

    /// Appends a space, unless there is one.
    fn add_space(&mut self) {
        let last = self.characters.last();
        if last.is_some_and(|last| !last.character.is_whitespace()) {
            let level = self.base_level();
            self.characters.push(ParagraphCharacter::gap(level));
        }
    }

    /// Joins the last row to the one that starts with `next`.
    fn join_rows(&mut self, next: Option<char>) {
        let mut before = self.characters.iter().rev().map(|found| found.character);
        let last = before.next();
        let is_hyphenated = last.is_some_and(is_hyphen)
            && before.next().is_some_and(char::is_lowercase)
            && next.is_some_and(char::is_lowercase);
        if let Some(row) = self.rows.last_mut() {
            row.is_hyphenated = is_hyphenated;
        }
        if let Some(last) = self.characters.last_mut() {
            last.divides_word = is_hyphenated;
        }
        if (RowBreak { last, next }).needs_space() {
            self.add_space();
        }
    }
}

impl SearchedCharacter for ParagraphCharacter {
    fn character(&self) -> char {
        self.character
    }

    fn divides_word(&self) -> bool {
        self.divides_word
    }
}

impl ParagraphCharacter {
    /// A space that no glyph shows, at the embedding level `level`.
    pub(crate) fn gap(level: Level) -> Self {
        Self {
            character: ' ',
            glyph: None,
            divides_word: false,
            level,
            source: None,
        }
    }

    /// The same character at the embedding level `level`.
    pub(crate) fn at_level(self, level: Level) -> Self {
        Self { level, ..self }
    }

    /// Whether the text around it is read from right to left.
    #[must_use]
    pub fn is_right_to_left(&self) -> bool {
        self.level.is_rtl()
    }

    /// How deeply the text around it is embedded in text of the other direction, by the Unicode
    /// bidirectional algorithm.
    #[must_use]
    pub fn level(&self) -> Level {
        self.level
    }

    /// Whether the same glyph shows it and `other`.
    pub(crate) fn is_shown_with(&self, other: &Self) -> bool {
        let position = |found: &Self| Some(found.glyph?.position);
        position(self).is_some() && position(self) == position(other)
    }

    /// The glyph that shows it, unless it is a space.
    fn visible_glyph(&self) -> Option<PlacedGlyph> {
        self.glyph.filter(|_| !self.character.is_whitespace())
    }

    /// Whether `next`, which is drawn after this, is where the text was already, by more than
    /// `tolerance`.
    fn is_repeated_by(&self, next: &Self, tolerance: f32) -> bool {
        let (Some(glyph), Some(next_glyph)) = (&self.glyph, &next.glyph) else {
            return false;
        };
        if glyph.position == next_glyph.position {
            return false;
        }
        let distance = next_glyph.start.x - glyph.start.x;
        distance < -tolerance || (self.character == next.character && distance < tolerance)
    }
}

impl PageContent {
    /// The text of `paragraph`, one of [`Self::text_columns`]; `None` when a line of it has no
    /// usable position.
    #[must_use]
    pub fn paragraph_text(&self, paragraph: &TextParagraph) -> Option<ParagraphText> {
        let first = self.lines.get(*paragraph.rows.first()?.first()?)?;
        let mut text = ParagraphText {
            frame: first.longest_text(self)?.text_frame()?,
            is_right_to_left: paragraph.is_right_to_left,
            characters: Vec::new(),
            rows: Vec::new(),
            text_start: 0,
        };
        for lines in &paragraph.rows {
            let next = lines.first().and_then(|line| self.lines.get(*line))?;
            if !text.rows.is_empty() {
                text.join_rows(next.characters.first().map(|found| found.character));
            }
            let start = text.characters.len();
            let mut from_left = lines.clone();
            if text.is_right_to_left {
                from_left.reverse();
            }
            for (index, line) in from_left.into_iter().enumerate() {
                if index > 0 {
                    text.add_space();
                }
                text.add_line(self, line);
            }
            let longest = lines
                .iter()
                .filter_map(|line| self.lines.get(*line)?.longest_text(self))
                .max_by_key(|object| object.text().map_or(0, |text| text.glyphs.len()))?;
            text.order_row(start, longest.font_size()?);
            let shown = text.characters.get(start..)?.iter();
            let cells = shown.filter_map(|found| found.glyph?.cell(self, &text.frame));
            let area = cells.reduce(|all, cell| all.union(&cell))?;
            let origin = longest.text_to_page()?.map_point(Point::default());
            text.rows.push(ParagraphRow {
                characters: start..text.characters.len(),
                baseline: text.frame.transform().map_point(origin).y,
                top: area.top,
                bottom: area.bottom,
                size: longest.font_size()?,
                is_hyphenated: false,
            });
        }
        if let Some(marker) = &paragraph.marker {
            let end = text.characters_of(&marker.span)?.end;
            let after = text.characters.iter().skip(end);
            let spaces = after.take_while(|found| found.character.is_whitespace());
            text.text_start = end.saturating_add(spaces.count());
        }
        Some(text)
    }
}

impl PlacedGlyph {
    /// Places the glyph at `position` of `content` in `frame`.
    fn new(content: &PageContent, position: GlyphPosition, frame: &LineFrame) -> Option<Self> {
        let object = content.object(position.object)?;
        let to_frame = frame.transform().post_concatenated(&object.text_to_page()?);
        let glyph = object.text()?.glyphs.get(position.glyph)?;
        Some(Self {
            position,
            start: to_frame.map_point(glyph.offset),
            end: to_frame.map_point(glyph.end()),
        })
    }

    /// Its cell in `frame`, as one of the glyphs of `content`.
    fn cell(&self, content: &PageContent, frame: &LineFrame) -> Option<Rect> {
        let object = content.object(self.position.object)?;
        let to_frame = frame.transform().post_concatenated(&object.text_to_page()?);
        object.text()?.cell_in(&to_frame, self.position.glyph)
    }
}

/// The characters on both sides of a place where text continues on the next row.
pub(crate) struct RowBreak {
    /// The last one of the row.
    pub(crate) last: Option<char>,
    /// The first one of the next row.
    pub(crate) next: Option<char>,
}

impl RowBreak {
    /// Whether there is a space between them when the rows are joined.
    pub(crate) fn needs_space(&self) -> bool {
        if self.last.is_some_and(is_hyphen) {
            return false;
        }
        !(self.last.is_some_and(is_written_without_spaces)
            && self.next.is_some_and(is_written_without_spaces))
    }
}

/// Whether `character` is of a script that has no spaces between words.
fn is_written_without_spaces(character: char) -> bool {
    matches!(
        character.script(),
        Script::Han | Script::Hiragana | Script::Katakana
    ) || matches!(character, '\u{3000}'..='\u{303F}' | '\u{FF00}'..='\u{FF65}')
}
