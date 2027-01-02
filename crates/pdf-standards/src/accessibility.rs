//! What a check of an existing document for accessibility finds.

use pdf_graphics::rect::Rect;
use pdf_object_reader::object_id::ObjectId;
use thiserror::Error;

use crate::conformance::ConformanceViolation;

/// Something in a document that keeps people from reading it, or that a person has to look at.
#[derive(Debug, Clone, PartialEq)]
pub struct AccessibilityFinding {
    /// What was found.
    pub kind: AccessibilityFindingKind,
    /// The object it is about, unless that is the document as a whole.
    pub object: Option<ObjectId>,
    /// The index of the page it is on, if it is on one.
    pub page: Option<usize>,
    /// Where it is on the page, in the coordinates of the unrotated page; `None` when it has no
    /// place or cannot be seen.
    pub bounds: Option<Rect>,
}

/// What a check found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessibilityFindingKind {
    /// The document breaks the standard.
    Violation(ConformanceViolation),
    /// A program cannot tell whether the document meets the standard, so a person has to.
    Review(ReviewTopic),
}

/// What only a person can judge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ReviewTopic {
    /// Whether the tags say what the content is, and are in the order it is meant to be read.
    #[error("do the tags fit the content, in the order it is meant to be read?")]
    ReadingOrder,
    /// Whether everything that looks like a heading is one, with the right level.
    #[error("are all headings tagged as such, with the right levels?")]
    Headings,
    /// Whether an alternative text says what its figure or formula does.
    #[error("does the alternative text say what this shows?")]
    AlternativeText,
    /// Whether the header cells of a table are those that describe the others.
    #[error("are the header cells of this table marked, for the right rows and columns?")]
    TableHeaders,
    /// Whether artifacts are only decoration.
    #[error("is everything that is left out when reading only decoration?")]
    Artifacts,
    /// Whether the language is the one the text is in, also where it changes.
    #[error("is the text in the languages that are stated?")]
    Language,
    /// Whether text stands out enough from what is behind it, and color is not the only way
    /// something is told.
    #[error("is there enough contrast, and is nothing told by color alone?")]
    Color,
}

impl AccessibilityFinding {
    /// Whether the document breaks the standard, rather than needing a person to look at it.
    #[must_use]
    pub fn is_violation(&self) -> bool {
        matches!(self.kind, AccessibilityFindingKind::Violation(_))
    }
}
