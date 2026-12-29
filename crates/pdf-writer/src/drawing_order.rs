//! Changes to the order in which a page draws its objects.

use std::collections::BTreeSet;

use pdf_page_content::{PageContent, PageObject, PageObjectId, PageObjectKind};

use crate::{
    content_sections::{ContentSections, Place},
    error::{WriteError, WriteResult},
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

impl DrawingOrder {
    /// Whether objects go above others, and not below them.
    pub(crate) fn is_upward(self) -> bool {
        matches!(self, Self::Front | Self::Forward)
    }
}

/// Finds a new place for objects of a page.
pub(crate) struct ObjectArranger<'a> {
    /// The content.
    content: &'a PageContent,
    /// Its parts.
    sections: &'a ContentSections,
    /// The identities of the objects.
    pub(crate) ids: BTreeSet<PageObjectId>,
    /// The objects, in drawing order.
    pub(crate) objects: Vec<&'a PageObject>,
}

impl<'a> ObjectArranger<'a> {
    /// Prepares to draw the objects `ids` of `content`, which has these `sections`, elsewhere.
    ///
    /// # Errors
    /// Fails when `content` has no such object.
    pub(crate) fn new(
        content: &'a PageContent,
        sections: &'a ContentSections,
        ids: &[PageObjectId],
    ) -> WriteResult<Self> {
        let ids: BTreeSet<PageObjectId> = ids.iter().copied().collect();
        let objects = ids
            .iter()
            .map(|id| {
                content
                    .object(*id)
                    .ok_or(WriteError::UnknownPageObject(*id))
            })
            .collect::<WriteResult<_>>()?;
        Ok(Self {
            content,
            sections,
            ids,
            objects,
        })
    }

    /// The place to draw the objects at to put them where `order` says, or `None` when they are
    /// there already.
    ///
    /// # Errors
    /// Fails when they cannot be drawn there and look the same.
    pub(crate) fn place(&self, order: DrawingOrder) -> WriteResult<Option<Place>> {
        let Some(place) = self.find_place(order) else {
            return Ok(None);
        };
        self.check_copyable()?;
        for object in &self.objects {
            self.check_movable(object)?;
        }
        if let Place::Before(position) = place
            && self.is_clipped_by_text([position])
        {
            return Err(WriteError::UneditableObject(
                "text clips what is drawn at its new place",
            ));
        }
        Ok(Some(place))
    }

    /// Finds the place without checking whether the objects can go there.
    fn find_place(&self, order: DrawingOrder) -> Option<Place> {
        let (first, last) = (self.ids.first()?, self.ids.last()?);
        let mut others = self
            .content
            .objects
            .iter()
            .filter(|other| !self.ids.contains(&other.id));
        match order {
            DrawingOrder::Front => others.any(|other| other.id > *first).then_some(Place::End),
            DrawingOrder::Back => others.any(|other| other.id < *last).then_some(Place::Start),
            DrawingOrder::Forward => {
                let mut above = others.filter(|other| other.id > *last);
                let passed = above.find(|other| self.overlaps(other))?;
                Some(self.place_above(passed))
            }
            DrawingOrder::Backward => {
                let below = others.take_while(|other| other.id < *first);
                let passed = below.filter(|other| self.overlaps(other)).last()?;
                Some(self.place_below(passed))
            }
        }
    }

    /// The place right above `object`, and outside of the group that sets up a state for it alone.
    fn place_above(&self, object: &PageObject) -> Place {
        let last = match object.scope {
            Some(scope) => self.sections.group(scope.save).and_then(|group| group.end),
            None => None,
        };
        // The operators of an object end before this one.
        let last = last.unwrap_or_else(|| object.operators.end.saturating_sub(1));
        self.sections.place_after(last)
    }

    /// The place right below `object`, and outside of the group that sets up a state for it alone.
    fn place_below(&self, object: &PageObject) -> Place {
        let first = object
            .scope
            .map_or(object.operators.start, |scope| scope.save);
        self.sections.place_before(first)
    }

    /// Whether what can be seen of `other` overlaps that of one of the objects.
    fn overlaps(&self, other: &PageObject) -> bool {
        // A shading fills the clip, and has no bounds when nothing restricts that.
        let is_unbounded = |object: &PageObject| {
            object.bounds.is_none() && matches!(object.kind, PageObjectKind::Shading)
        };
        self.objects
            .iter()
            .any(|object| match (object.bounds, other.bounds) {
                (Some(bounds), Some(area)) => bounds.intersection(&area).is_some(),
                (None, None) => is_unbounded(object) && is_unbounded(other),
                _ => is_unbounded(object) || is_unbounded(other),
            })
    }

    /// Fails when `object` cannot leave its place, together with the others, without changing how
    /// something else looks or is tagged.
    fn check_movable(&self, object: &PageObject) -> WriteResult<()> {
        if let PageObjectKind::Text(text) = &object.kind
            && text.rendering_mode.clips()
        {
            return Err(WriteError::UneditableObject("it clips what follows it"));
        }
        for marked in self.sections.marked_around(object.operators.start) {
            if !marked.is_tagged {
                continue;
            }
            let stays = |other: &PageObject| {
                marked.section.encloses(other.operators.start) && !self.ids.contains(&other.id)
            };
            if self.content.objects.iter().any(stays) {
                return Err(WriteError::UneditableObject(
                    "it is tagged together with other objects",
                ));
            }
        }
        Ok(())
    }

    /// Fails when one of the objects cannot be drawn elsewhere and look the same.
    pub(crate) fn check_copyable(&self) -> WriteResult<()> {
        if self.is_clipped_by_text(self.objects.iter().map(|object| object.operators.start)) {
            return Err(WriteError::UneditableObject("it is clipped by text"));
        }
        Ok(())
    }

    /// Whether text restricts what is painted at one of `positions`.
    fn is_clipped_by_text(&self, positions: impl IntoIterator<Item = usize>) -> bool {
        StateTrail::read(self.content, &positions.into_iter().collect())
            .values()
            .any(StateTrail::clips_to_text)
    }
}
