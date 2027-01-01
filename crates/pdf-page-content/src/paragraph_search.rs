//! Searches for text in paragraphs.

use std::ops::Range;

use crate::{
    page_content::PageContent,
    paragraph_text::ParagraphText,
    text_match::TextMatch,
    text_query::{Needle, TextQuery},
};

/// Which paragraph of a [`PageContent`] one is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ParagraphId {
    /// The index of its column among the [`PageContent::text_columns`].
    pub column: usize,
    /// Its index in the column.
    pub index: usize,
}

/// Part of a paragraph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParagraphSpan {
    /// The paragraph.
    pub paragraph: ParagraphId,
    /// The characters of its [`ParagraphText`].
    pub characters: Range<usize>,
}

/// A place where searched text occurs in a paragraph.
#[derive(Debug, Clone, PartialEq)]
pub struct ParagraphMatch {
    /// Where it is in the content.
    pub span: ParagraphSpan,
    /// The text there, and where it is on the page.
    pub found: TextMatch,
}

impl PageContent {
    /// Where `query` occurs in the paragraphs, without overlaps, also where it continues on the
    /// next line. Paragraphs come in the order of [`Self::text_columns`]. What form XObjects draw
    /// is not searched, but [`Self::read_form`] returns content that can be.
    ///
    /// A word that seems to be divided by a hyphen at the end of a line is found with and without
    /// the hyphen. When only whole words match, its parts do not. Ligatures such as `\u{FB01}` are
    /// the same as the letters they stand for.
    ///
    /// Text that is clipped or drawn invisibly is found too, as is text that cannot be replaced.
    #[must_use]
    pub fn find_in_paragraphs(&self, query: &TextQuery) -> Vec<ParagraphMatch> {
        let needle = query.without_ligatures().needle();
        let mut matches = Vec::new();
        for (column, found) in self.text_columns().iter().enumerate() {
            for (index, paragraph) in found.paragraphs.iter().enumerate() {
                let Some(text) = self.paragraph_text(paragraph) else {
                    continue;
                };
                matches.extend(text.find(&needle, ParagraphId { column, index }));
            }
        }
        matches
    }
}

impl ParagraphText {
    /// Where `needle` occurs in it, the text of `paragraph`.
    fn find(
        &self,
        needle: &Needle,
        paragraph: ParagraphId,
    ) -> impl Iterator<Item = ParagraphMatch> {
        let found = needle.occurrences(&self.characters).into_iter();
        found.filter_map(move |characters| {
            let quads = self.selected_areas(characters.clone());
            let length = self.characters.len();
            let found = TextMatch::new(characters.clone(), length, quads, |range| {
                self.text_in(range)
            })?;
            let span = ParagraphSpan {
                paragraph,
                characters,
            };
            Some(ParagraphMatch { span, found })
        })
    }
}
