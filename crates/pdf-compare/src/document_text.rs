//! The words of a document.

use std::ops::Range;

use pdf_page_content::{PageText, PlacedWord};

use crate::text_range::{TextArea, TextRange};

/// The words of a document, with their places.
#[derive(Debug, Clone, Default)]
pub struct DocumentText {
    /// The words, in drawing order.
    pub(crate) words: Vec<PlacedWord>,
    /// The lines they form.
    pub(crate) lines: Vec<DocumentLine>,
    /// The lines of each page.
    pub(crate) pages: Vec<Range<usize>>,
}

/// A line of a document.
#[derive(Debug, Clone)]
pub(crate) struct DocumentLine {
    /// The indices of its words. There is at least one.
    pub(crate) words: Range<usize>,
    /// The zero-based index of its page.
    pub(crate) page: usize,
}

impl DocumentText {
    /// Adds the words of the next page. Pages without text have to be added too, since pages are
    /// numbered in the order they are added.
    pub fn add_page(&mut self, text: &PageText) {
        let first_line = self.lines.len();
        let page = self.pages.len();
        for line in text.word_lines() {
            let start = self.words.len();
            self.words.extend(line.words);
            self.lines.push(DocumentLine {
                words: start..self.words.len(),
                page,
            });
        }
        self.pages.push(first_line..self.lines.len());
    }

    /// The number of pages added.
    #[must_use]
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// The words of `line`.
    pub(crate) fn words_of(&self, line: &DocumentLine) -> &[PlacedWord] {
        self.words.get(line.words.clone()).unwrap_or_default()
    }

    /// The line that has the word with this `index`.
    fn line_of(&self, index: usize) -> Option<&DocumentLine> {
        let after = self.lines.partition_point(|line| line.words.start <= index);
        self.lines.get(after.checked_sub(1)?)
    }

    /// The index of the page that shows the word with this `index`.
    pub(crate) fn page_of(&self, index: usize) -> Option<usize> {
        Some(self.line_of(index)?.page)
    }

    /// Whether the word with this `index` is the last one of its line.
    pub(crate) fn ends_line(&self, index: usize) -> bool {
        let line = self.line_of(index);
        line.is_some_and(|line| line.words.end == index.saturating_add(1))
    }

    /// The text and place of the words with these `indices`.
    pub(crate) fn range(&self, indices: impl Iterator<Item = usize>) -> TextRange {
        let mut range = TextRange::default();
        for index in indices {
            let (Some(word), Some(page)) = (self.words.get(index), self.page_of(index)) else {
                continue;
            };
            if word.follows_space && !range.text.is_empty() {
                range.text.push(' ');
            }
            range.text.push_str(&word.text);
            for quad in &word.quads {
                let area = TextArea {
                    page,
                    quad: quad.clone(),
                };
                let extended = range.areas.last().and_then(|last| last.extended_by(&area));
                match range.areas.last_mut().zip(extended) {
                    Some((last, extended)) => *last = extended,
                    None => range.areas.push(area),
                }
            }
        }
        range
    }
}
