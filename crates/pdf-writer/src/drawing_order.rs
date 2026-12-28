//! Changes to the order in which a page draws its objects.

use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

use pdf_page_content::{PageContent, PageObject, PageObjectId, PageObjectKind};

use crate::{
    content_sections::ContentSections,
    error::{WriteError, WriteResult},
    object_edit::ObjectEdit,
    state_trail::StateTrail,
};

/// Where objects go in the drawing order. Later objects cover earlier ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawingOrder {
    /// Above everything.
    Front,
    /// Below everything.
    Back,
    /// Above the next object that overlaps them.
    Forward,
    /// Below the previous object that overlaps them.
    Backward,
}

/// The changes to the objects of a page.
#[derive(Default)]
pub(crate) struct ObjectChanges {
    /// Those to each object itself.
    pub(crate) edits: BTreeMap<PageObjectId, ObjectEdit>,
    /// The operators before which objects are drawn instead of where they are.
    pub(crate) moves: BTreeMap<PageObjectId, usize>,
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

/// Finds new places for objects of a page.
pub(crate) struct ObjectArranger<'a> {
    /// The content.
    content: &'a PageContent,
    /// Its parts.
    sections: ContentSections,
}

impl<'a> ObjectArranger<'a> {
    /// Prepares to rearrange `content`, in which the operators at `tagged` begin tagged content.
    pub(crate) fn new(content: &'a PageContent, tagged: &BTreeSet<usize>) -> Self {
        Self {
            content,
            sections: ContentSections::read(&content.stream.operators, tagged),
        }
    }

    /// The operator before which `objects` are drawn to put them where `order` says, or `None`
    /// when they are there already.
    ///
    /// # Errors
    /// Fails when they cannot be drawn there and look the same.
    pub(crate) fn place(
        &self,
        objects: &BTreeSet<PageObjectId>,
        order: DrawingOrder,
    ) -> WriteResult<Option<usize>> {
        let Some(place) = self.find_place(objects, order) else {
            return Ok(None);
        };
        for id in objects {
            let object = self
                .content
                .object(*id)
                .ok_or(WriteError::UnknownPageObject(*id))?;
            self.check_movable(object, objects)?;
        }
        let is_between = place > 0 && place < self.content.stream.operators.len();
        if is_between && StateTrail::before(self.content, place).clips_to_text() {
            return Err(WriteError::UneditableObject(
                "text clips what is drawn at its new place",
            ));
        }
        Ok(Some(place))
    }

    /// Finds the place without checking whether the objects can go there.
    fn find_place(&self, objects: &BTreeSet<PageObjectId>, order: DrawingOrder) -> Option<usize> {
        let (first, last) = (objects.first()?, objects.last()?);
        let mut others = self
            .content
            .objects
            .iter()
            .filter(|other| !objects.contains(&other.id));
        match order {
            DrawingOrder::Front => others
                .any(|other| other.id > *first)
                .then_some(self.content.stream.operators.len()),
            DrawingOrder::Back => others.any(|other| other.id < *last).then_some(0),
            DrawingOrder::Forward => {
                let mut above = others.filter(|other| other.id > *last);
                let passed = above.find(|other| self.overlaps(objects, other))?;
                Some(self.sections.place_after(self.extent(passed).end))
            }
            DrawingOrder::Backward => {
                let below = others.take_while(|other| other.id < *first);
                let passed = below.filter(|other| self.overlaps(objects, other)).last()?;
                Some(self.sections.place_before(self.extent(passed).start))
            }
        }
    }

    /// The operators that paint `object`, with those that set up a state for it alone.
    fn extent(&self, object: &PageObject) -> Range<usize> {
        let group = object
            .scope
            .and_then(|scope| self.sections.group(scope.save));
        group.unwrap_or_else(|| object.operators.clone())
    }

    /// Whether what can be seen of `other` overlaps that of one of `objects`.
    fn overlaps(&self, objects: &BTreeSet<PageObjectId>, other: &PageObject) -> bool {
        let Some(area) = other.bounds else {
            return false;
        };
        objects
            .iter()
            .filter_map(|id| self.content.object(*id)?.bounds)
            .any(|bounds| bounds.intersection(&area).is_some())
    }

    /// Fails when `object` cannot be drawn elsewhere, together with the others of `moved`, without
    /// changing how it or something else looks or is tagged.
    fn check_movable(
        &self,
        object: &PageObject,
        moved: &BTreeSet<PageObjectId>,
    ) -> WriteResult<()> {
        self.check_copyable(object)?;
        if let PageObjectKind::Text(text) = &object.kind
            && text.rendering_mode.clips()
        {
            return Err(WriteError::UneditableObject("it clips what follows it"));
        }
        let start = object.operators.start;
        for section in self.sections.marked_around(start) {
            let mut painted = self
                .content
                .objects
                .iter()
                .filter(|other| section.operators.contains(&other.operators.start));
            if section.is_tagged && painted.any(|other| !moved.contains(&other.id)) {
                return Err(WriteError::UneditableObject(
                    "it is tagged together with other objects",
                ));
            }
        }
        Ok(())
    }

    /// Fails when `object` cannot be drawn elsewhere and look the same.
    pub(crate) fn check_copyable(&self, object: &PageObject) -> WriteResult<()> {
        if StateTrail::before(self.content, object.operators.start).clips_to_text() {
            return Err(WriteError::UneditableObject("it is clipped by text"));
        }
        Ok(())
    }
}
