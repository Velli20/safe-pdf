//! The changes to the objects of a page.

use std::collections::BTreeMap;

use pdf_page_content::PageObjectId;

use crate::{content_sections::Place, object_edit::ObjectEdit};

/// The changes to the objects of a page.
#[derive(Default)]
pub(crate) struct ObjectChanges {
    /// Those to each object itself.
    pub(crate) edits: BTreeMap<PageObjectId, ObjectEdit>,
    /// The places where objects are drawn instead of where they are.
    pub(crate) moves: BTreeMap<PageObjectId, Place>,
    /// The copies drawn above everything.
    pub(crate) copies: Vec<ObjectCopy>,
}

/// A copy of an object.
pub(crate) struct ObjectCopy {
    /// The original.
    pub(crate) object: PageObjectId,
    /// How the copy differs from it.
    pub(crate) edit: ObjectEdit,
}

impl ObjectChanges {
    /// Whether nothing changes.
    pub(crate) fn is_empty(&self) -> bool {
        self.edits.is_empty() && !self.draws_elsewhere()
    }

    /// Whether objects are drawn in other places than theirs.
    pub(crate) fn draws_elsewhere(&self) -> bool {
        !self.moves.is_empty() || !self.copies.is_empty()
    }
}
