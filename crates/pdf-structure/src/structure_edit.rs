//! Changes to the order and nesting of structure elements.

use std::iter;

use crate::{
    error::{StructureError, StructureResult},
    structure_tree::{StructureContent, StructureElement, StructureElementId, StructureTree},
};

/// A place among the content of an element, or among the top-level elements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StructurePlace {
    /// The element; `None` for the top level, which holds only elements.
    pub parent: Option<StructureElementId>,
    /// The number of contents before it.
    pub index: usize,
}

impl StructureTree {
    /// The element with the identity `id`, to change what it is and says.
    ///
    /// # Errors
    /// Fails when there is none.
    pub fn element_mut(
        &mut self,
        id: StructureElementId,
    ) -> StructureResult<&mut StructureElement> {
        id.select_mut(&mut self.elements)
            .ok_or(StructureError::UnknownElement(id))
    }

    /// The identities of all elements, in the order of [`Self::elements`].
    pub fn ids(&self) -> impl Iterator<Item = StructureElementId> + use<> {
        (0..self.elements.len()).map(StructureElementId)
    }

    /// The elements that are in the tree, in reading order. Each precedes those in it.
    pub fn reading_order(&self) -> impl Iterator<Item = StructureElementId> {
        let mut pending: Vec<_> = self.roots.iter().rev().copied().collect();
        iter::from_fn(move || {
            let next = pending.pop()?;
            let contents = self.element(next).map(StructureElement::content);
            let children = contents.unwrap_or_default().iter().rev();
            pending.extend(children.filter_map(StructureContent::element));
            Some(next)
        })
    }

    /// Where the element `id` is; `None` when it is not in the tree, as after
    /// [`Self::dissolve`].
    #[must_use]
    pub fn place_of(&self, id: StructureElementId) -> Option<StructurePlace> {
        if let Some(index) = self.roots.iter().position(|root| *root == id) {
            return Some(StructurePlace {
                parent: None,
                index,
            });
        }
        self.reading_order().find_map(|parent| {
            let content = self.element(parent).ok()?.content();
            let index = content
                .iter()
                .position(|content| content.element() == Some(id))?;
            Some(StructurePlace {
                parent: Some(parent),
                index,
            })
        })
    }

    /// Adds `element` at `place`, before what is there now.
    ///
    /// # Errors
    /// Fails without changing the tree when there is no such place.
    pub fn insert(
        &mut self,
        place: StructurePlace,
        element: StructureElement,
    ) -> StructureResult<StructureElementId> {
        let id = StructureElementId(self.elements.len());
        self.put(place, StructureContent::Element(id))?;
        self.elements.push(element);
        Ok(id)
    }

    /// Moves what is at `from` to `to`, before what is there once it is gone from `from`. An
    /// element moves with all that is in it.
    ///
    /// # Errors
    /// Fails without changing the tree when there is no such place, an element would be in itself,
    /// or content other than an element would be at the top level.
    pub fn relocate(&mut self, from: StructurePlace, to: StructurePlace) -> StructureResult<()> {
        let content = self.content_at(from)?;
        if let (Some(moved), Some(parent)) = (content.element(), to.parent)
            && self.contains(moved, parent)
        {
            return Err(StructureError::NestedInItself(moved));
        }
        self.take(from);
        if let Err(error) = self.put(to, content) {
            self.put(from, content)?;
            return Err(error);
        }
        Ok(())
    }

    /// Removes the element `id`, and puts what is in it in its place.
    ///
    /// # Errors
    /// Fails without changing the tree when there is no such element in it, or it holds content
    /// other than elements at the top level.
    pub fn dissolve(&mut self, id: StructureElementId) -> StructureResult<()> {
        let place = self
            .place_of(id)
            .ok_or(StructureError::UnknownElement(id))?;
        let content = self.element(id)?.content();
        let is_grouping = content.iter().all(|content| content.element().is_some());
        if place.parent.is_none() && !is_grouping {
            return Err(StructureError::ContentOutsideElements);
        }
        let content = std::mem::take(&mut self.element_mut(id)?.content);
        self.take(place);
        for (offset, content) in content.into_iter().enumerate() {
            let index = place.index.saturating_add(offset);
            self.put(StructurePlace { index, ..place }, content)?;
        }
        Ok(())
    }

    /// Whether `inner` is `outer` or in it.
    fn contains(&self, outer: StructureElementId, inner: StructureElementId) -> bool {
        let mut pending = vec![outer];
        while let Some(next) = pending.pop() {
            if next == inner {
                return true;
            }
            let contents = self.element(next).map(StructureElement::content);
            let contents = contents.unwrap_or_default().iter();
            pending.extend(contents.filter_map(StructureContent::element));
        }
        false
    }

    /// What is at `place`.
    fn content_at(&self, place: StructurePlace) -> StructureResult<StructureContent> {
        let content = match place.parent {
            Some(parent) => self.element(parent)?.content().get(place.index).copied(),
            None => {
                let root = self.roots.get(place.index);
                root.map(|root| StructureContent::Element(*root))
            }
        };
        content.ok_or(StructureError::UnknownPlace)
    }

    /// Removes what is at `place`, where something is.
    fn take(&mut self, place: StructurePlace) {
        match place.parent {
            Some(parent) => {
                if let Some(element) = parent.select_mut(&mut self.elements) {
                    element.content.remove(place.index);
                }
            }
            None => {
                self.roots.remove(place.index);
            }
        }
    }

    /// Inserts `content` at `place`.
    fn put(&mut self, place: StructurePlace, content: StructureContent) -> StructureResult<()> {
        let Some(parent) = place.parent else {
            let root = content
                .element()
                .ok_or(StructureError::ContentOutsideElements)?;
            if place.index > self.roots.len() {
                return Err(StructureError::UnknownPlace);
            }
            self.roots.insert(place.index, root);
            return Ok(());
        };
        let siblings = &mut self.element_mut(parent)?.content;
        if place.index > siblings.len() {
            return Err(StructureError::UnknownPlace);
        }
        siblings.insert(place.index, content);
        Ok(())
    }
}

impl StructureContent {
    /// The child element that it is, if it is one.
    #[must_use]
    pub fn element(&self) -> Option<StructureElementId> {
        match self {
            Self::Element(element) => Some(*element),
            Self::Marked(_) | Self::Annotation { .. } | Self::ExternalObject { .. } => None,
        }
    }
}
