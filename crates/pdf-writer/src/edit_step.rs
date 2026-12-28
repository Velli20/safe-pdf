//! What is undone at once.

use std::collections::BTreeSet;

use pdf_annotation_core::{AnnotationEdit, NextIdentities, RecordedOperations};

/// The pages that a change to a document affects.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChangedPages {
    /// The indices of the pages that draw something else.
    content: BTreeSet<usize>,
    /// The first index at which there is another page than before.
    first_moved: Option<usize>,
    /// The pages with other annotations or field values.
    annotations: BTreeSet<u32>,
}

impl ChangedPages {
    /// Only the page at `index` draws something else.
    #[must_use]
    pub fn content(index: usize) -> Self {
        Self {
            content: BTreeSet::from([index]),
            ..Self::default()
        }
    }

    /// Pages were inserted, removed or reordered, the first of them at `index`.
    #[must_use]
    pub fn moved_from(index: usize) -> Self {
        Self {
            first_moved: Some(index),
            ..Self::default()
        }
    }

    /// Only the annotations or field values of `pages` changed.
    pub(crate) fn annotations(pages: BTreeSet<u32>) -> Self {
        Self {
            annotations: pages,
            ..Self::default()
        }
    }

    /// Adds the pages in `other`.
    #[must_use]
    pub fn and(mut self, other: Self) -> Self {
        self.content.extend(other.content);
        self.annotations.extend(other.annotations);
        self.first_moved = match (self.first_moved, other.first_moved) {
            (Some(first), Some(second)) => Some(first.min(second)),
            (first, second) => first.or(second),
        };
        self
    }

    /// The indices of the pages that draw something else, in order. Those from
    /// [`Self::first_moved`] on are left out.
    pub fn changed_content(&self) -> impl Iterator<Item = usize> {
        let end = self.first_moved.unwrap_or(usize::MAX);
        self.content.range(..end).copied()
    }

    /// The first index at which there may be another page than before. Everything about the
    /// pages from there on may have changed. `None` when all pages are where they were.
    #[must_use]
    pub fn first_moved(&self) -> Option<usize> {
        self.first_moved
    }

    /// The pages with other annotations or field values, in order.
    ///
    /// As in the annotations themselves, these are
    /// [page numbers](crate::DocumentEditor::page_numbers), not current indices.
    pub fn changed_annotations(&self) -> impl Iterator<Item = u32> {
        self.annotations.iter().copied()
    }
}

/// Something that was done in a step.
pub(crate) enum StepEntry {
    /// The next of the changes to the document was made. If annotations were edited for it, these
    /// are the identities that new ones got from then on.
    Change(Option<NextIdentities>),
    /// Annotations or fields were edited.
    Annotations(RecordedOperations),
}

/// Changes that are undone and made again together.
#[derive(Default)]
pub(crate) struct EditStep {
    /// What was done, in order.
    pub(crate) entries: Vec<StepEntry>,
    /// The changes to annotations and fields.
    pub(crate) annotations: AnnotationEdit,
    /// The pages that all of them affect.
    pub(crate) pages: ChangedPages,
}

impl EditStep {
    /// The number of changes to the document.
    pub(crate) fn change_count(&self) -> usize {
        let entries = self.entries.iter();
        entries
            .filter(|entry| matches!(entry, StepEntry::Change(_)))
            .count()
    }

    /// Adds what was changed after this step.
    pub(crate) fn append(&mut self, later: Self) {
        self.entries.extend(later.entries);
        self.annotations.append(later.annotations);
        self.pages = std::mem::take(&mut self.pages).and(later.pages);
    }
}
