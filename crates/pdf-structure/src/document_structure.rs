//! The logical structure of an existing document.

use std::collections::HashMap;

use num_traits::ToPrimitive;
use pdf_object_reader::object_id::ObjectId;

use crate::{
    structure_role::StructureRole,
    structure_tree::{StructureContent, StructureElement, StructureElementId, StructureTree},
};

/// The logical structure that an existing document states.
///
/// Damaged parts are left out or mended: elements that contain themselves are listed once, and
/// content whose page is missing or wrong is found through the parent tree.
#[derive(Debug, Clone, Default)]
pub struct DocumentStructure {
    /// The elements.
    pub tree: StructureTree,
    /// Whether the document declares that it follows the conventions of tagged PDF.
    pub is_marked: bool,
    /// The natural language of the document.
    pub language: Option<String>,
    /// Where the elements come from, indexed by the identity of each.
    pub(crate) sources: Vec<ElementSource>,
    /// The content of the elements on each page, in reading order.
    pub(crate) pages: HashMap<ObjectId, Vec<TaggedContent>>,
    /// The elements of marked content in form XObjects, by the key of each form in the parent tree
    /// and the marked-content identifier.
    pub(crate) forms: HashMap<i64, Vec<Option<StructureElementId>>>,
}

/// Where an element of an existing document comes from.
#[derive(Debug, Clone, Default)]
pub struct ElementSource {
    /// The object that holds it, unless its parent does.
    pub object: Option<ObjectId>,
    /// The element it is in.
    pub parent: Option<StructureElementId>,
    /// Whether its type is neither defined by PDF 1.7 nor mapped to one that is.
    pub is_unmapped: bool,
    /// Whether it is a table cell that lists its headers.
    pub lists_headers: bool,
}

/// Content on a page with the element it belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaggedContent {
    /// The element.
    pub element: StructureElementId,
    /// The content, which is never an element.
    pub content: StructureContent,
}

impl DocumentStructure {
    /// Whether the document has a logical structure.
    #[must_use]
    pub fn is_tagged(&self) -> bool {
        !self.tree.is_empty()
    }

    /// The content that belongs to elements on the page `page`, in reading order.
    #[must_use]
    pub fn page_contents(&self, page: ObjectId) -> &[TaggedContent] {
        self.pages.get(&page).map_or(&[], Vec::as_slice)
    }

    /// The element that the content `identifier` of a form XObject belongs to according to the
    /// parent tree, in which the form has the key `key`. This is for content no element lists.
    #[must_use]
    pub fn form_content_element(&self, key: i64, identifier: u32) -> Option<StructureElementId> {
        *self.forms.get(&key)?.get(identifier.to_usize()?)?
    }

    /// The element `id`; `None` when it is of another document.
    #[must_use]
    pub fn element(&self, id: StructureElementId) -> Option<&StructureElement> {
        self.tree.element(id).ok()
    }

    /// Where the element `id` comes from.
    #[must_use]
    pub fn source(&self, id: StructureElementId) -> Option<&ElementSource> {
        id.select(&self.sources)
    }

    /// The element `id` with those it is in, from the inside out.
    pub fn ancestry(&self, id: StructureElementId) -> impl Iterator<Item = StructureElementId> {
        std::iter::successors(Some(id), |id| self.source(*id)?.parent)
    }

    /// The page that the first content in `id` is on; `None` when it has none.
    #[must_use]
    pub fn first_page(&self, id: StructureElementId) -> Option<ObjectId> {
        let mut pending = vec![StructureContent::Element(id)];
        while let Some(content) = pending.pop() {
            let StructureContent::Element(element) = content else {
                return content.page();
            };
            let contents = self.element(element).map(StructureElement::content);
            pending.extend(contents.into_iter().flatten().rev());
        }
        None
    }

    /// Whether `id` is in an element that is not part of the document proper.
    #[must_use]
    pub fn is_in_artifact(&self, id: StructureElementId) -> bool {
        self.ancestry(id)
            .filter_map(|id| self.element(id))
            .any(|element| *element.role.standard() == StructureRole::Artifact)
    }

    /// The language of `id`, which it can take from an element it is in or from the document.
    #[must_use]
    pub fn language_of(&self, id: StructureElementId) -> Option<&str> {
        self.ancestry(id)
            .filter_map(|id| self.element(id)?.language.as_deref())
            .next()
            .or(self.language.as_deref())
    }
}
