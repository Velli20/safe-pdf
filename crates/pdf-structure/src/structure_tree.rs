//! The logical structure of tagged PDF.

use std::collections::{BTreeMap, BTreeSet};

use pdf_object_reader::object_id::ObjectId;

use crate::{
    error::{StructureError, StructureResult},
    marked_content::MarkedContent,
    structure_role::StructureRole,
};

/// Identifies an element of a [`StructureTree`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StructureElementId(pub(crate) usize);

/// What belongs to a structure element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StructureContent {
    /// Content drawn on a page.
    Marked(MarkedContent),
    /// An annotation, such as a link.
    Annotation {
        /// The annotation.
        annotation: ObjectId,
        /// The page it is on.
        page: ObjectId,
    },
    /// An image or form XObject that belongs to the element as a whole, which existing documents
    /// can state. What is added to a document is marked where the page draws it instead.
    ExternalObject {
        /// The XObject.
        object: ObjectId,
        /// The page that draws it.
        page: ObjectId,
    },
    /// A child element.
    Element(StructureElementId),
}

impl StructureContent {
    /// The page the content is on; `None` for an element.
    #[must_use]
    pub fn page(&self) -> Option<ObjectId> {
        match self {
            Self::Marked(marked) => Some(marked.page),
            Self::Annotation { page, .. } | Self::ExternalObject { page, .. } => Some(*page),
            Self::Element(_) => None,
        }
    }
}

/// The rows and columns a table cell covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellSpan {
    /// The number of columns.
    pub columns: usize,
    /// The number of rows.
    pub rows: usize,
}

impl Default for CellSpan {
    fn default() -> Self {
        Self {
            columns: 1,
            rows: 1,
        }
    }
}

/// An element of the logical structure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructureElement {
    /// What the element is.
    pub role: StructureRole,
    /// A description read out instead of the content, for figures and formulas.
    pub alternative_text: Option<String>,
    /// The text the content stands for, when it cannot be extracted correctly.
    pub actual_text: Option<String>,
    /// What an abbreviation stands for.
    pub expansion: Option<String>,
    /// The natural language, when it differs from the parent's.
    pub language: Option<String>,
    /// The rows and columns covered, for the cells of a table.
    pub cell_span: CellSpan,
    /// The content, in reading order.
    pub(crate) content: Vec<StructureContent>,
}

impl StructureElement {
    /// An empty element.
    #[must_use]
    pub fn new(role: StructureRole) -> Self {
        Self {
            role,
            alternative_text: None,
            actual_text: None,
            expansion: None,
            language: None,
            cell_span: CellSpan::default(),
            content: Vec::new(),
        }
    }

    /// The content, in reading order.
    #[must_use]
    pub fn content(&self) -> &[StructureContent] {
        &self.content
    }

    /// Whether there is a description to read out.
    #[must_use]
    pub fn has_alternative_text(&self) -> bool {
        self.alternative_text
            .as_deref()
            .is_some_and(|text| !text.is_empty())
    }

    /// The number of annotations in the element.
    #[must_use]
    pub fn annotation_count(&self) -> usize {
        self.content()
            .iter()
            .filter(|content| matches!(content, StructureContent::Annotation { .. }))
            .count()
    }
}

/// The logical structure of a document. A document with no elements is left untagged.
///
/// Elements are told apart by their position only, so using one of another document may go
/// unnoticed.
#[derive(Debug, Clone, Default)]
pub struct StructureTree {
    /// Every element, indexed by its identity.
    pub(crate) elements: Vec<StructureElement>,
    /// The top-level elements.
    pub(crate) roots: Vec<StructureElementId>,
    /// An element that was used but is not in the tree, which is reported on saving.
    unknown: Option<StructureElementId>,
}

impl StructureTree {
    /// Whether nothing is tagged.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.elements.is_empty()
    }

    /// Appends `element` below `parent`, or at the top level.
    ///
    /// A `parent` that is not in this tree makes saving the document fail.
    pub fn add(
        &mut self,
        parent: Option<StructureElementId>,
        element: StructureElement,
    ) -> StructureElementId {
        let id = StructureElementId(self.elements.len());
        self.elements.push(element);
        match parent {
            // An element cannot be its own parent.
            Some(parent) if parent == id => self.unknown = Some(parent),
            Some(parent) => self.attach(parent, StructureContent::Element(id)),
            None => self.roots.push(id),
        }
        id
    }

    /// Appends `annotation`, which is on `page`, to the content of `element`.
    ///
    /// An `element` that is not in this tree makes saving the document fail.
    pub fn attach_annotation(
        &mut self,
        element: StructureElementId,
        annotation: ObjectId,
        page: ObjectId,
    ) {
        self.attach(element, StructureContent::Annotation { annotation, page });
    }

    /// Appends content to `element`, in reading order.
    pub fn attach(&mut self, element: StructureElementId, content: StructureContent) {
        match self.elements.get_mut(element.0) {
            Some(element) => element.content.push(content),
            None => self.unknown = Some(element),
        }
    }

    /// The element with the identity `id`.
    ///
    /// # Errors
    /// Fails when there is none.
    pub fn element(&self, id: StructureElementId) -> StructureResult<&StructureElement> {
        self.elements
            .get(id.0)
            .ok_or(StructureError::UnknownElement(id))
    }

    /// Every element, in the order they were added. That is not the order they are read in, and
    /// dissolved elements stay among them without content. [`Self::reading_order`] has neither.
    #[must_use]
    pub fn elements(&self) -> &[StructureElement] {
        &self.elements
    }

    /// The top-level elements.
    #[must_use]
    pub fn roots(&self) -> &[StructureElementId] {
        &self.roots
    }

    /// The element for the whole document, if everything else is in it.
    #[must_use]
    pub fn document_element(&self) -> Option<StructureElementId> {
        let [only] = self.roots.as_slice() else {
            return None;
        };
        let element = self.elements.get(only.0)?;
        (element.role == StructureRole::Document).then_some(*only)
    }

    /// Fails when an element that is not in the tree was used.
    pub fn check_elements(&self) -> StructureResult<()> {
        match self.unknown {
            Some(id) => Err(StructureError::UnknownElement(id)),
            None => Ok(()),
        }
    }

    /// The element each annotation and XObject belongs to, by its object.
    #[must_use]
    pub fn object_elements(&self) -> BTreeMap<ObjectId, StructureElementId> {
        let mut elements = BTreeMap::new();
        for (index, element) in self.elements.iter().enumerate() {
            for content in &element.content {
                let object = match content {
                    StructureContent::Annotation { annotation, .. } => *annotation,
                    StructureContent::ExternalObject { object, .. } => *object,
                    StructureContent::Marked(_) | StructureContent::Element(_) => continue,
                };
                elements.insert(object, StructureElementId(index));
            }
        }
        elements
    }

    /// The pages, forms, annotations and other objects that belong to elements.
    #[must_use]
    pub fn tagged_objects(&self) -> BTreeSet<ObjectId> {
        self.elements
            .iter()
            .flat_map(|element| &element.content)
            .filter_map(|content| match content {
                StructureContent::Marked(marked) => Some(marked.container()),
                StructureContent::Annotation { annotation, .. } => Some(*annotation),
                StructureContent::ExternalObject { object, .. } => Some(*object),
                StructureContent::Element(_) => None,
            })
            .collect()
    }

    /// Removes the content on `page`, which is no longer in the document.
    pub fn forget_page(&mut self, page: ObjectId) {
        self.retain_content(|content| content.page() != Some(page));
    }

    /// Removes marked content that was not drawn after all.
    pub fn forget_marked(&mut self, discarded: &[MarkedContent]) {
        self.retain_content(|content| match content {
            StructureContent::Marked(marked) => !discarded.contains(marked),
            _ => true,
        });
    }

    /// Keeps only the content for which `keep` returns `true`.
    fn retain_content(&mut self, keep: impl Fn(&StructureContent) -> bool) {
        for element in &mut self.elements {
            element.content.retain(&keep);
        }
    }
}

impl StructureElementId {
    /// The item of `items` that belongs to the element, when there is one for each element.
    #[must_use]
    pub fn select<T>(self, items: &[T]) -> Option<&T> {
        items.get(self.0)
    }

    /// The item of `items` that belongs to the element, to change it.
    pub fn select_mut<T>(self, items: &mut [T]) -> Option<&mut T> {
        items.get_mut(self.0)
    }
}
