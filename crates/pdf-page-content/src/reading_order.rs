//! The order that the characters of a row are read in.

use unicode_bidi::{BidiClass, BidiInfo, Level, bidi_class};

use crate::{
    line_builder::WORD_GAP,
    paragraph_text::{ParagraphCharacter, ParagraphText},
};

/// How far a glyph moves what follows, in fractions of the font size, if it is more than a mark on
/// another one.
const LEAST_ADVANCE: f32 = 0.05;

impl ParagraphText {
    /// The direction that most of its text is read in, as an embedding level.
    pub(crate) fn base_level(&self) -> Level {
        if self.is_right_to_left {
            Level::rtl()
        } else {
            Level::ltr()
        }
    }

    /// Puts the characters from the one at `start` on, which are those of a row of the font size
    /// `size` from left to right, in the order they are read in. Nothing changes for text that is
    /// only read from left to right.
    pub(crate) fn order_row(&mut self, start: usize, size: f32) {
        let has_rtl = self.characters.iter().skip(start).any(|found| {
            matches!(
                bidi_class(found.character),
                BidiClass::R | BidiClass::AL | BidiClass::AN
            )
        });
        if !has_rtl && !self.is_right_to_left {
            return;
        }
        let row = RowGlyphs::new(self.characters.split_off(start), size);
        self.characters
            .extend(row.in_reading_order(self.base_level()));
    }

    /// The indices of the characters of the row with this `index`, from left to right.
    #[must_use]
    pub fn visual_order(&self, index: usize) -> Vec<usize> {
        let Some(row) = self.rows.get(index) else {
            return Vec::new();
        };
        let characters = self.characters.get(row.characters.clone());
        let levels = characters.unwrap_or_default().iter();
        let levels: Vec<_> = levels.map(ParagraphCharacter::level).collect();
        let order = BidiInfo::reorder_visual(&levels).into_iter();
        order
            .map(|position| position.saturating_add(row.characters.start))
            .collect()
    }
}

/// The characters of a row by the glyphs that show them, from left to right.
struct RowGlyphs {
    /// The characters of each glyph.
    glyphs: Vec<Vec<ParagraphCharacter>>,
}

impl RowGlyphs {
    /// Divides `row`, whose font size is `size`.
    fn new(row: Vec<ParagraphCharacter>, size: f32) -> Self {
        let mut glyphs: Vec<Vec<ParagraphCharacter>> = Vec::new();
        // Gaps are found again below, as they only are between glyphs drawn from left to right.
        for found in row.into_iter().filter(|found| found.glyph.is_some()) {
            let same = glyphs.last_mut().filter(|glyph| {
                let mut shown = glyph.iter();
                shown.any(|last| last.is_shown_with(&found))
            });
            match same {
                Some(glyph) => glyph.push(found),
                None => glyphs.push(vec![found]),
            }
        }
        let mut row = Self { glyphs };
        row.sort(size);
        row.add_gaps(size);
        row
    }

    /// Sorts the glyphs by their place when they are drawn in the order they are read in.
    fn sort(&mut self, size: f32) {
        let start = |glyph: &[ParagraphCharacter]| {
            let shown = glyph.iter().find_map(|found| found.glyph);
            shown.map_or(0.0, |shown| shown.start.x)
        };
        let is_mark = |glyph: &[ParagraphCharacter]| {
            let shown = glyph.iter().find_map(|found| found.glyph);
            shown.is_some_and(|shown| shown.end.x - shown.start.x < LEAST_ADVANCE * size)
        };
        let glyphs = std::mem::take(&mut self.glyphs);
        let letters = glyphs.iter().filter(|glyph| !is_mark(glyph));
        if letters.is_sorted_by(|a, b| start(a) <= start(b)) {
            self.glyphs = glyphs;
            return;
        }
        // Marks stay behind their letter.
        let mut clusters: Vec<Vec<Vec<ParagraphCharacter>>> = Vec::new();
        for glyph in glyphs {
            match clusters.last_mut().filter(|_| is_mark(&glyph)) {
                Some(cluster) => cluster.push(glyph),
                None => clusters.push(vec![glyph]),
            }
        }
        let place =
            |cluster: &[Vec<ParagraphCharacter>]| cluster.first().map_or(0.0, |glyph| start(glyph));
        clusters.sort_by(|a, b| place(a).total_cmp(&place(b)));
        self.glyphs = clusters.into_iter().flatten().collect();
    }

    /// Adds spaces for the gaps between words that no glyph shows.
    fn add_gaps(&mut self, size: f32) {
        let glyphs = std::mem::take(&mut self.glyphs);
        let mut end: Option<f32> = None;
        for glyph in glyphs {
            let shown = glyph.iter().find_map(|found| found.glyph);
            let is_space = |glyph: &[ParagraphCharacter]| {
                glyph.iter().all(|found| found.character.is_whitespace())
            };
            let is_after_space = self.glyphs.last().is_some_and(|last| is_space(last));
            let gap = shown
                .zip(end)
                .map_or(0.0, |(shown, end)| shown.start.x - end);
            if gap > WORD_GAP * size && !is_after_space && !is_space(&glyph) {
                self.glyphs
                    .push(vec![ParagraphCharacter::gap(Level::ltr())]);
            }
            let own_end = shown.map(|shown| shown.end.x);
            end = end.into_iter().chain(own_end).reduce(f32::max);
            self.glyphs.push(glyph);
        }
    }

    /// The characters as they are read in text with the embedding level `base`.
    fn in_reading_order(self, base: Level) -> Vec<ParagraphCharacter> {
        let mut text = String::new();
        let mut starts = Vec::new();
        for glyph in &self.glyphs {
            starts.push(text.len());
            text.extend(glyph.iter().map(|found| found.character));
        }
        // The levels tell which parts were reversed for display, and reversing them again gives
        // the order before that.
        let bidi = BidiInfo::new(&text, Some(base));
        let level = |start: &usize| bidi.levels.get(*start).copied().unwrap_or(base);
        let levels: Vec<_> = starts.iter().map(level).collect();
        let mut glyphs: Vec<_> = self.glyphs.into_iter().map(Some).collect();
        let order = BidiInfo::reorder_visual(&levels).into_iter();
        let ordered = order.filter_map(|position| {
            let level = *levels.get(position)?;
            let glyph = glyphs.get_mut(position)?.take()?;
            Some(glyph.into_iter().map(move |found| found.at_level(level)))
        });
        ordered.flatten().collect()
    }
}
