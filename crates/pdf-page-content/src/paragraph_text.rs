//! The text of a paragraph, with the places of its glyphs.

use std::ops::Range;

use pdf_graphics::{LineFrame, point::Point};
use unicode_script::{Script, UnicodeScript};

use crate::{
    page_content::PageContent,
    text_line::{GlyphPosition, TextSpan},
    text_paragraph::TextParagraph,
};

/// The text of a [`TextParagraph`] as one run of characters.
///
/// Positions are in the [`frame`](Self::frame), in which x grows along the rows and y towards the
/// next one, in points.
#[derive(Debug, Clone)]
pub struct ParagraphText {
    /// The coordinate system of the positions.
    pub frame: LineFrame,
    /// The characters of all rows. Rows are joined by a space, unless one ends with a space or a
    /// hyphen or the script has no spaces between words.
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
    /// The font size of most of the text, in points on the page.
    pub size: f32,
    /// Whether it ends with a hyphen that seems to divide a word.
    pub is_hyphenated: bool,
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

    /// The characters that `span` stands for; `None` when some are not in the paragraph.
    #[must_use]
    pub fn characters_of(&self, span: &TextSpan) -> Option<Range<usize>> {
        let index_of = |character| {
            let place = Some(LinePlace {
                line: span.line,
                character,
            });
            let mut characters = self.characters.iter();
            characters.position(|found| found.source == place)
        };
        let after = |character: usize| Some(index_of(character.checked_sub(1)?)?.saturating_add(1));
        let Range { start, end } = span.characters;
        if start == end {
            let place = index_of(start).or_else(|| after(end))?;
            return Some(place..place);
        }
        Some(index_of(start)?..after(end)?)
    }

    /// Appends the characters of the line with this `index` among those of `content`.
    fn add_line(&mut self, content: &PageContent, index: usize) {
        let Some(line) = content.lines.get(index) else {
            return;
        };
        for (character, found) in line.characters.iter().enumerate() {
            let glyph = found
                .glyph
                .and_then(|position| PlacedGlyph::new(content, position, &self.frame));
            self.characters.push(ParagraphCharacter {
                character: found.character,
                glyph,
                source: Some(LinePlace {
                    line: index,
                    character,
                }),
            });
        }
    }

    /// Appends a space, unless there is one.
    fn add_space(&mut self) {
        let last = self.characters.last();
        if last.is_some_and(|last| !last.character.is_whitespace()) {
            self.characters.push(ParagraphCharacter {
                character: ' ',
                glyph: None,
                source: None,
            });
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
        let is_joined = last.is_some_and(is_hyphen)
            || (last.is_some_and(is_written_without_spaces)
                && next.is_some_and(is_written_without_spaces));
        if !is_joined {
            self.add_space();
        }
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
            for (index, line) in lines.iter().enumerate() {
                if index > 0 {
                    text.add_space();
                }
                text.add_line(self, *line);
            }
            let longest = lines
                .iter()
                .filter_map(|line| self.lines.get(*line)?.longest_text(self))
                .max_by_key(|object| object.text().map_or(0, |text| text.glyphs.len()))?;
            let origin = longest.text_to_page()?.map_point(Point::default());
            text.rows.push(ParagraphRow {
                characters: start..text.characters.len(),
                baseline: text.frame.transform().map_point(origin).y,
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
}

/// Whether `character` can divide a word at the end of a row.
fn is_hyphen(character: char) -> bool {
    matches!(character, '-' | '\u{AD}' | '\u{2010}')
}

/// Whether `character` is of a script that has no spaces between words.
fn is_written_without_spaces(character: char) -> bool {
    matches!(
        character.script(),
        Script::Han | Script::Hiragana | Script::Katakana
    ) || matches!(character, '\u{3000}'..='\u{303F}' | '\u{FF00}'..='\u{FF65}')
}
