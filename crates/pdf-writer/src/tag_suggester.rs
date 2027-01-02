//! Guesses of tags for a document without any.

use std::collections::{BTreeMap, BTreeSet};

use num_traits::ToPrimitive;
use pdf_document::page::PdfPage;
use pdf_object_reader::object_id::ObjectId;
use pdf_structure::StructureRole;

use crate::{
    page_marks::PageMarks,
    suggested_page::{BlockText, DraftBlock, DraftPage, FontSizes},
    tag_suggestion::{SuggestedArtifacts, TagSuggestion},
};

/// How much larger than most of the text a heading is at least.
const HEADING_RATIO: f32 = 1.15;
/// The most rows of a heading.
const MOST_HEADING_ROWS: usize = 3;
/// The most characters of a heading.
const MOST_HEADING_CHARACTERS: usize = 200;
/// The deepest level of a heading.
const DEEPEST_HEADING: u8 = 6;
/// The part of a page at the top and at the bottom that headers and footers are in.
const MARGIN: f32 = 0.12;
/// On how many pages a header or footer is at least.
const FEWEST_REPETITIONS: usize = 2;

/// Collects what the pages of a document seem to consist of.
#[derive(Default)]
pub(crate) struct TagSuggester {
    /// The pages so far.
    pages: Vec<DraftPage>,
}

/// Text in a margin, which tells whether that on another page is the same.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct MarginText {
    /// Whether it is at the top.
    is_top: bool,
    /// The text, with every number the same.
    text: String,
}

/// The font sizes that are those of headings.
struct HeadingSizes {
    /// The size of most of the text.
    body: f32,
    /// Those of headings in halves of a point, from the smallest to the largest.
    sizes: BTreeSet<u32>,
}

impl TagSuggester {
    /// Adds `page`, the one at `index`, whose untagged content is in `marks` and whose
    /// `annotations` are untagged.
    pub(crate) fn add_page(
        &mut self,
        index: usize,
        marks: &PageMarks,
        page: &PdfPage,
        annotations: &[ObjectId],
    ) {
        let page = DraftPage::divide(index, marks, page, annotations);
        self.pages.push(page);
    }

    /// Decides what depends on all pages.
    pub(crate) fn finish(mut self) -> TagSuggestion {
        self.remove_repeated_margins();
        let headings = HeadingSizes::of(&self.pages);
        let mut suggestion = TagSuggestion::default();
        let mut previous = 0_u8;
        for page in self.pages {
            for mut block in page.blocks {
                let level = block.text.as_ref().and_then(|text| headings.level(text));
                if let Some(level) = level {
                    previous = level.min(previous.saturating_add(1));
                    block.element.role = StructureRole::Heading(previous);
                }
                suggestion.elements.push(block.element);
            }
            if !page.artifacts.is_empty() {
                suggestion.artifacts.push(SuggestedArtifacts {
                    page: page.index,
                    objects: page.artifacts,
                });
            }
        }
        suggestion
    }

    /// Makes text that several pages have in the same margin artifacts.
    fn remove_repeated_margins(&mut self) {
        let mut pages: BTreeMap<MarginText, BTreeSet<usize>> = BTreeMap::new();
        for page in &self.pages {
            for text in page
                .blocks
                .iter()
                .filter_map(|block| page.margin_text(block))
            {
                pages.entry(text).or_default().insert(page.index);
            }
        }
        for page in &mut self.pages {
            let blocks = std::mem::take(&mut page.blocks);
            let (repeated, kept): (Vec<_>, Vec<_>) = blocks.into_iter().partition(|block| {
                let text = page.margin_text(block);
                let pages = text.and_then(|text| pages.get(&text));
                pages.is_some_and(|pages| pages.len() >= FEWEST_REPETITIONS)
            });
            page.blocks = kept;
            let repeated = repeated.iter().flat_map(|block| block.element.objects());
            page.artifacts.extend(repeated);
        }
    }
}

impl DraftPage {
    /// The text of `block` if it is in the top or bottom margin and nothing but text.
    fn margin_text(&self, block: &DraftBlock) -> Option<MarginText> {
        let text = block.text.as_ref()?;
        if block.element.has_annotation() {
            return None;
        }
        let (bounds, visible) = (block.element.bounds?, self.visible?.normalized());
        let margin = visible.height() * MARGIN;
        let is_top = bounds.top > visible.bottom - margin;
        let is_bottom = bounds.bottom < visible.top + margin;
        if !is_top && !is_bottom {
            return None;
        }
        let mut pattern = String::new();
        for character in text.text.chars() {
            if !character.is_ascii_digit() {
                pattern.push(character);
            } else if !pattern.ends_with('0') {
                pattern.push('0');
            }
        }
        Some(MarginText {
            is_top,
            text: pattern,
        })
    }
}

impl BlockText {
    /// The number of characters that can be seen.
    fn length(&self) -> usize {
        let characters = self.text.chars();
        characters.filter(|one| !one.is_whitespace()).count()
    }

    /// Whether it is as short as headings are and has words.
    fn can_be_heading(&self) -> bool {
        self.rows <= MOST_HEADING_ROWS
            && self.length() <= MOST_HEADING_CHARACTERS
            && self.text.chars().any(char::is_alphabetic)
    }
}

impl HeadingSizes {
    /// Finds the sizes of the headings on `pages`.
    fn of(pages: &[DraftPage]) -> Self {
        let blocks = pages.iter().flat_map(|page| &page.blocks);
        let texts: Vec<_> = blocks.filter_map(|block| block.text.as_ref()).collect();
        let mut all = FontSizes::default();
        for text in &texts {
            all.add_characters(text.size, text.length());
        }
        let mut headings = Self {
            body: all.most_common().unwrap_or_default(),
            sizes: BTreeSet::new(),
        };
        let sizes = texts.iter().filter_map(|text| headings.halves(text));
        headings.sizes = sizes.collect();
        headings
    }

    /// The size of `text` in halves of a point, if it can be a heading.
    fn halves(&self, text: &BlockText) -> Option<u32> {
        if text.size < self.body * HEADING_RATIO || !text.can_be_heading() {
            return None;
        }
        (text.size * 2.0).round().to_u32()
    }

    /// The level of the heading that `text` is, if it is one. Larger ones have a lower level.
    fn level(&self, text: &BlockText) -> Option<u8> {
        let size = self.halves(text)?;
        let larger = self.sizes.range(size..).count().to_u8();
        Some(larger.unwrap_or(DEEPEST_HEADING).min(DEEPEST_HEADING))
    }
}
