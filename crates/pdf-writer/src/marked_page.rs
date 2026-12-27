//! Marked-content identifiers of pages.

use std::collections::BTreeSet;

use crate::{
    error::WriteResult, object_ref::ObjectRef, object_write_error::ObjectWriteError, page::Page,
};

/// Content of a page that belongs to a structure element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MarkedContent {
    /// The page.
    pub(crate) page: ObjectRef<Page>,
    /// The marked-content identifier on that page.
    pub(crate) identifier: u32,
}

/// A page being drawn, with the marked-content identifiers it uses.
#[derive(Debug)]
pub(crate) struct MarkedPage {
    /// The page.
    pub(crate) page: ObjectRef<Page>,
    /// The identifiers of content the page had before.
    used: BTreeSet<u32>,
    /// The least identifier that may be free.
    next: u32,
    /// What was marked in this drawing.
    pub(crate) added: Vec<MarkedContent>,
}

impl MarkedPage {
    /// Starts drawing on `page`, whose content already uses the identifiers `used`.
    pub(crate) fn new(page: ObjectRef<Page>, used: BTreeSet<u32>) -> Self {
        Self {
            page,
            used,
            next: 0,
            added: Vec::new(),
        }
    }

    /// Allocates an identifier for more content.
    ///
    /// # Errors
    /// Fails when none are left.
    pub(crate) fn mark(&mut self) -> WriteResult<MarkedContent> {
        let identifier = (self.next..u32::MAX)
            .find(|identifier| !self.used.contains(identifier))
            .ok_or(ObjectWriteError::TooManyObjects)?;
        self.next = identifier.saturating_add(1);
        let marked = MarkedContent {
            page: self.page,
            identifier,
        };
        self.added.push(marked);
        Ok(marked)
    }
}
