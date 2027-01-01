//! What a comparison of text returns.

use crate::{page_matching::PageMatching, text_range::TextRange};

/// What differs between the text of two documents.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DocumentDifferences {
    /// What was added, removed or changed, in reading order. Repeated lines come after the rest.
    pub text: Vec<TextDifference>,
    /// Text that is in both documents, but in another place among the rest. Text that is only on
    /// another line or page is not in it.
    pub moved: Vec<MovedText>,
    /// Which pages belong together.
    pub pages: PageMatching,
}

/// Text that is not the same in both documents.
#[derive(Debug, Clone, PartialEq)]
pub struct TextDifference {
    /// The text in the document before; empty when text was added.
    pub before: TextRange,
    /// The text in the document after; empty when text was removed.
    pub after: TextRange,
    /// Whether it is in a line that repeats on several pages, such as a page header. It is only
    /// returned where that first occurs.
    pub is_repeated: bool,
}

/// How text differs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DifferenceKind {
    /// It is only in the document after.
    Added,
    /// It is only in the document before.
    Removed,
    /// It is in place of other text.
    Changed,
}

/// Text that is in another place.
#[derive(Debug, Clone, PartialEq)]
pub struct MovedText {
    /// Where it was.
    pub before: TextRange,
    /// Where it is.
    pub after: TextRange,
}

impl TextDifference {
    /// How the text differs.
    #[must_use]
    pub fn kind(&self) -> DifferenceKind {
        if self.before.is_empty() {
            DifferenceKind::Added
        } else if self.after.is_empty() {
            DifferenceKind::Removed
        } else {
            DifferenceKind::Changed
        }
    }
}

impl DocumentDifferences {
    /// Whether the documents have the same text in the same order, and no page without text was
    /// added or removed.
    ///
    /// Other pages can be [added](PageMatching::added) and [removed](PageMatching::removed) by
    /// text that continues on more or fewer of them, which is no difference.
    #[must_use]
    pub fn is_same_text(&self) -> bool {
        self.text.is_empty() && self.moved.is_empty() && !self.pages.has_unmatched_textless()
    }
}
