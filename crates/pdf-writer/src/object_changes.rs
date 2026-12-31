//! The changes to the objects of a page.

use std::collections::BTreeMap;

use pdf_page_content::{PageContent, PageObjectId};

use crate::{
    content_sections::Place, drawing_order::DrawingOrder, error::WriteResult,
    object_edit::ObjectEdit, paragraph_edit::ParagraphEdit, paragraph_reflow::ParagraphReflow,
    text_rewriter::RewriteContext,
};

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
    /// The paragraphs whose text changes, which are not laid out yet.
    pub(crate) paragraphs: Vec<ParagraphEdit>,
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

    /// Lays out the changed paragraphs, which are part of `content`.
    ///
    /// # Errors
    /// Fails when no font can draw new text, or text would leave the clip it is drawn in.
    pub(crate) fn lay_out_paragraphs(
        &mut self,
        content: &PageContent,
        context: &mut RewriteContext<'_>,
    ) -> WriteResult<()> {
        for paragraph in std::mem::take(&mut self.paragraphs) {
            let layouts = ParagraphReflow::new(content, &paragraph)?.lay_out(context)?;
            for (id, layout) in layouts {
                self.edits.entry(id).or_default().layout = Some(layout);
            }
        }
        Ok(())
    }

    /// Whether the text of a paragraph that the object `id` shows part of changes.
    pub(crate) fn changes_paragraph_of(&self, id: PageObjectId) -> bool {
        let mut paragraphs = self.paragraphs.iter();
        paragraphs.any(|paragraph| paragraph.contains(id))
    }

    /// Whether nothing changes.
    pub(crate) fn is_empty(&self) -> bool {
        self.edits.is_empty() && self.paragraphs.is_empty() && !self.draws_elsewhere()
    }

    /// Whether objects are drawn in other places than theirs.
    pub(crate) fn draws_elsewhere(&self) -> bool {
        !self.moves.is_empty() || !self.copies.is_empty()
    }
}
