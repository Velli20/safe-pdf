//! Which texts are headings.

use std::collections::HashMap;

use num_traits::ToPrimitive;
use pdf_page_content::ListMarkerKind;

use crate::{document_block::Heading, page_item::TextItem};

/// How much larger than other text a heading is.
const LARGER_RATIO: f32 = 1.12;
/// The most characters of a heading.
const LONGEST_HEADING: usize = 200;
/// The most characters of one that is only bold.
const LONGEST_BOLD_HEADING: usize = 120;
/// The most rows of a heading.
const MOST_ROWS: usize = 4;

/// The font sizes of a document, in half points, as they differ by rounding.
pub(crate) struct HeadingSizes {
    /// That of most of the text.
    text: u32,
    /// Those of headings from the largest on.
    headings: Vec<u32>,
    /// Whether most of the text is bold, so that this does not tell headings apart.
    is_text_bold: bool,
}

impl HeadingSizes {
    /// Finds the sizes among `texts`, all of a document.
    pub(crate) fn find<'a>(texts: impl Iterator<Item = &'a TextItem> + Clone) -> Self {
        let mut lengths: HashMap<u32, usize> = HashMap::new();
        let (mut all, mut bold) = (0_usize, 0_usize);
        for text in texts.clone() {
            let count = text.length();
            let length = lengths.entry(half_points(text.size)).or_default();
            *length = length.saturating_add(count);
            all = all.saturating_add(count);
            if text.paragraph.text.is_bold() {
                bold = bold.saturating_add(count);
            }
        }
        // The smaller of two equally common sizes is that of the text.
        let most = lengths
            .into_iter()
            .max_by_key(|(size, length)| (*length, std::cmp::Reverse(*size)));
        let mut sizes = Self {
            text: most.map_or(0, |(size, _)| size),
            headings: Vec::new(),
            is_text_bold: bold.saturating_mul(2) > all,
        };
        let headings = texts.filter(|text| sizes.is_large_heading(text));
        let mut headings: Vec<_> = headings.map(|text| half_points(text.size)).collect();
        headings.sort_unstable_by(|a, b| b.cmp(a));
        headings.dedup();
        sizes.headings = headings;
        sizes
    }

    /// The size of most of the text, in points; `None` when there is no text.
    pub(crate) fn text_size(&self) -> Option<f32> {
        (self.text > 0).then(|| points(self.text))
    }

    /// The sizes of the heading levels, in points.
    pub(crate) fn level_sizes(&self) -> Vec<f32> {
        let levels = self
            .headings
            .iter()
            .take(usize::from(Heading::DEEPEST_LEVEL));
        levels.map(|size| points(*size)).collect()
    }

    /// The level of `text` if it is a heading.
    pub(crate) fn level(&self, text: &TextItem) -> Option<u8> {
        let deeper = if self.is_large_heading(text) {
            let size = half_points(text.size);
            self.headings.iter().position(|heading| *heading == size)?
        } else if self.is_bold_heading(text) {
            self.headings.len()
        } else {
            return None;
        };
        let level = u8::try_from(deeper.saturating_add(1)).unwrap_or(u8::MAX);
        Some(level.min(Heading::DEEPEST_LEVEL))
    }

    /// Whether `text` is a heading by its size.
    fn is_large_heading(&self, text: &TextItem) -> bool {
        let is_short = text.rows <= MOST_ROWS && text.length() <= LONGEST_HEADING;
        is_short && text.size >= LARGER_RATIO * points(self.text) && could_be_heading(text)
    }

    /// Whether `text` is a heading by its weight.
    fn is_bold_heading(&self, text: &TextItem) -> bool {
        if self.is_text_bold || text.rows > 1 || text.length() > LONGEST_BOLD_HEADING {
            return false;
        }
        if half_points(text.size) < self.text || !could_be_heading(text) {
            return false;
        }
        let ends_sentence = text.paragraph.text.text().ends_with(['.', ':', ',', ';']);
        text.paragraph.text.is_bold() && !ends_sentence
    }
}

/// Whether `text` has words, and no bullet before them.
fn could_be_heading(text: &TextItem) -> bool {
    let has_bullet = text
        .marker
        .as_ref()
        .is_some_and(|marker| matches!(marker.kind, ListMarkerKind::Bullet | ListMarkerKind::Dash));
    let content = text.paragraph.text.text();
    let mut letters = content
        .chars()
        .filter(|character| character.is_alphabetic());
    !has_bullet && letters.next().is_some() && content.chars().nth(1).is_some()
}

/// A font size in half points.
fn half_points(size: f32) -> u32 {
    (size * 2.0).round().to_u32().unwrap_or_default()
}

/// The font size that `half_points` stand for.
fn points(half_points: u32) -> f32 {
    half_points.to_f32().unwrap_or_default() / 2.0
}
