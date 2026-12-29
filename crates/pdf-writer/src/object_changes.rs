//! The changes to the objects of a page.

use std::collections::BTreeMap;

use pdf_page_content::PageObjectId;

use crate::{content_sections::Place, drawing_order::DrawingOrder, object_edit::ObjectEdit};

/// The changes to the objects of a page.
#[derive(Default)]
pub(crate) struct ObjectChanges {
    /// Those to each object itself.
    pub(crate) edits: BTreeMap<PageObjectId, ObjectEdit>,
    /// The objects that are drawn elsewhere than where they are.
    pub(crate) moves: BTreeMap<PageObjectId, ObjectMove>,
    /// The number of times objects were moved.
    move_count: i64,
    /// The copies drawn above everything.
    pub(crate) copies: Vec<ObjectCopy>,
}

/// A new place of an object.
pub(crate) struct ObjectMove {
    /// The place.
    pub(crate) place: Place,
    /// Its order among what is moved to the same place. Objects moved together share it and keep
    /// their own order.
    pub(crate) rank: i64,
}

/// A copy of an object.
pub(crate) struct ObjectCopy {
    /// The original.
    pub(crate) object: PageObjectId,
    /// How the copy differs from it.
    pub(crate) edit: ObjectEdit,
}

impl ObjectChanges {
    /// Moves `objects` to `place`, where `order` puts them. They go above what was moved up to
    /// it before, or below what was moved down to it.
    pub(crate) fn move_to(
        &mut self,
        objects: impl IntoIterator<Item = PageObjectId>,
        place: Place,
        order: DrawingOrder,
    ) {
        self.move_count = self.move_count.saturating_add(1);
        let rank = if order.is_upward() {
            self.move_count
        } else {
            self.move_count.saturating_neg()
        };
        let moved = objects.into_iter();
        self.moves
            .extend(moved.map(|object| (object, ObjectMove { place, rank })));
    }

    /// Whether nothing changes.
    pub(crate) fn is_empty(&self) -> bool {
        self.edits.is_empty() && !self.draws_elsewhere()
    }

    /// Whether objects are drawn in other places than theirs.
    pub(crate) fn draws_elsewhere(&self) -> bool {
        !self.moves.is_empty() || !self.copies.is_empty()
    }
}
