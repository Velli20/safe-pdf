//! The words of a page.

use pdf_graphics::quad::Quad;
use unicode_bidi::{BidiClass, BidiInfo, Level, bidi_class};
use unicode_script::{Script, UnicodeScript};

use crate::{
    page_text::{PageText, TextPart},
    text_line::{LineCharacter, TextLine},
};

/// How many lines before a line are searched for the same text at the same place.
const REPEAT_DISTANCE: usize = 8;
/// How far apart text can be that is drawn twice, as to look bold, in fractions of its height.
const REPEAT_SHIFT: f32 = 0.2;

/// The words of a line of text.
#[derive(Debug, Clone, PartialEq)]
pub struct WordLine {
    /// The words that can be seen, in reading order. There is at least one.
    pub words: Vec<PlacedWord>,
}

/// A word and where it is.
///
/// Words are divided by spaces and wide gaps. A character of a script that is written without
/// spaces is a word of its own.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedWord {
    /// The word with its punctuation, and with the letters that ligatures stand for.
    pub text: String,
    /// Whether a space separates it from the word before, also when that one ends a line.
    pub follows_space: bool,
    /// The areas it covers in page space, in reading order. There is one for each text object that
    /// shows part of it.
    pub quads: Vec<Quad>,
}

impl PageText {
    /// The words of each line, in drawing order; what is in forms comes after the rest. Words that
    /// cannot be seen are left out, as described at [`Self::find`], and so are lines that are drawn
    /// again at the same place.
    ///
    /// Words of lines that run from right to left are in the order they are read in.
    #[must_use]
    pub fn word_lines(&self) -> Vec<WordLine> {
        let mut lines: Vec<WordLine> = Vec::new();
        for part in &self.parts {
            for line in &part.lines {
                let words = part.words(line);
                if words.is_empty() {
                    continue;
                }
                let line = WordLine { words };
                let mut before = lines.iter().rev().take(REPEAT_DISTANCE);
                if !before.any(|before| before.is_repeated_by(&line)) {
                    lines.push(line);
                }
            }
        }
        lines
    }
}

impl TextPart {
    /// The words of `line` that can be seen, in reading order.
    fn words(&self, line: &TextLine) -> Vec<PlacedWord> {
        let characters = self.reading_order(line);
        let mut words = Vec::new();
        let mut follows_space = characters
            .first()
            .is_some_and(|first| !is_word_alone(first.character));
        let parts = characters.chunk_by(|found, next| {
            let is_divided = is_word_alone(found.character) || is_word_alone(next.character);
            !is_divided && found.character.is_whitespace() == next.character.is_whitespace()
        });
        for characters in parts {
            if characters
                .iter()
                .all(|found| found.character.is_whitespace())
            {
                follows_space = true;
                continue;
            }
            let areas = self.areas(characters);
            if areas.iter().any(|area| area.is_visible) {
                words.push(PlacedWord {
                    text: characters.iter().map(|found| found.character).collect(),
                    follows_space,
                    quads: areas.into_iter().map(|area| area.quad).collect(),
                });
            }
            follows_space = false;
        }
        words
    }

    /// The characters of `line` in the order they are read in. Text from right to left is mostly
    /// drawn from left to right, which is the reverse.
    pub(crate) fn reading_order(&self, line: &TextLine) -> Vec<LineCharacter> {
        let characters = &line.characters;
        let is_right_to_left =
            |class: BidiClass| matches!(class, BidiClass::R | BidiClass::AL | BidiClass::AN);
        let classes = || characters.iter().map(|found| bidi_class(found.character));
        let right_to_left = classes().filter(|class| is_right_to_left(*class)).count();
        if right_to_left == 0 || !self.is_drawn_forward(characters) {
            return characters.clone();
        }
        let left_to_right = classes().filter(|class| *class == BidiClass::L).count();
        let base = if right_to_left >= left_to_right {
            Level::rtl()
        } else {
            Level::ltr()
        };
        // The letters of one glyph are in reading order already.
        let glyphs: Vec<&[LineCharacter]> = characters
            .chunk_by(|found, next| found.glyph.is_some() && found.glyph == next.glyph)
            .collect();
        let first_letters: String = glyphs
            .iter()
            .filter_map(|letters| letters.first())
            .map(|found| found.character)
            .collect();
        let bidi = BidiInfo::new(&first_letters, Some(base));
        // Text with characters that end paragraphs has no single order.
        let [paragraph] = bidi.paragraphs.as_slice() else {
            return characters.clone();
        };
        let levels = bidi.reordered_levels_per_char(paragraph, paragraph.range.clone());
        // Exchanging the order of the runs turns the order drawn into the one read, as it does the
        // other way around.
        BidiInfo::reorder_visual(&levels)
            .into_iter()
            .filter_map(|index| glyphs.get(index))
            .flat_map(|letters| letters.iter().copied())
            .collect()
    }

    /// Whether the last of `characters` is drawn after the first one, in the direction that the
    /// glyphs stand in.
    fn is_drawn_forward(&self, characters: &[LineCharacter]) -> bool {
        let quad = |found: &LineCharacter| {
            let areas = self.areas(std::slice::from_ref(found));
            areas.into_iter().next().map(|area| area.quad)
        };
        let visible = |found: &&LineCharacter| !found.character.is_whitespace();
        let first = characters.iter().find(visible).and_then(quad);
        let last = characters.iter().rev().find(visible).and_then(quad);
        let (Some(first), Some(last)) = (first, last) else {
            return false;
        };
        let [start, end, ..] = first.corners;
        let [next, ..] = last.corners;
        (next.x - start.x) * (end.x - start.x) + (next.y - start.y) * (end.y - start.y) > 0.0
    }
}

impl WordLine {
    /// Whether `next` shows the same text at almost the same place.
    fn is_repeated_by(&self, next: &Self) -> bool {
        if self.words.len() != next.words.len() {
            return false;
        }
        let mut words = self.words.iter().zip(&next.words);
        words.all(|(word, next)| word.is_repeated_by(next))
    }
}

impl PlacedWord {
    /// Whether `next` is the same word at almost the same place.
    fn is_repeated_by(&self, next: &Self) -> bool {
        if self.text != next.text {
            return false;
        }
        let (Some(quad), Some(next)) = (self.quads.first(), next.quads.first()) else {
            return false;
        };
        let [start, _, _, above] = quad.corners;
        let [next, ..] = next.corners;
        let height = (above.x - start.x).hypot(above.y - start.y);
        (next.x - start.x).hypot(next.y - start.y) <= REPEAT_SHIFT * height
    }
}

/// Whether `character` is of a script that is written without spaces between words, so that it is
/// compared on its own.
fn is_word_alone(character: char) -> bool {
    matches!(
        character.script(),
        Script::Han
            | Script::Hiragana
            | Script::Katakana
            | Script::Thai
            | Script::Lao
            | Script::Khmer
            | Script::Myanmar
    ) || matches!(character, '\u{3001}'..='\u{303F}' | '\u{FF01}'..='\u{FF65}')
}
