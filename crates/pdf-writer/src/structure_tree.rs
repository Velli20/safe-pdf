//! The logical structure of tagged PDF.

use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    annotation_object::AnnotationObject, error::WriteResult, object_ref::ObjectRef,
    object_store::ObjectStore, page::Page, structure_role::StructureRole,
    to_pdf_object::ToPdfObject,
};

/// Identifies an element of a [`StructureTree`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StructureElementId(usize);

/// What belongs to a structure element besides its child elements.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StructureContent {
    /// Content drawn on a page.
    Marked {
        /// The page.
        page: ObjectRef<Page>,
        /// The marked-content identifier on that page.
        marked_content: u32,
    },
    /// An annotation, such as a link.
    Annotation(ObjectRef<AnnotationObject>),
    /// A child element.
    Element(StructureElementId),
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
    /// The natural language, when it differs from the parent's.
    pub language: Option<String>,
    /// The content, in reading order.
    content: Vec<StructureContent>,
}

impl StructureElement {
    /// An empty element.
    #[must_use]
    pub fn new(role: StructureRole) -> Self {
        Self {
            role,
            alternative_text: None,
            actual_text: None,
            language: None,
            content: Vec::new(),
        }
    }
}

/// The logical structure of a document. A document with no elements is left untagged.
#[derive(Debug, Clone, Default)]
pub struct StructureTree {
    /// Every element, indexed by its identity.
    elements: Vec<StructureElement>,
    /// The top-level elements.
    #[expect(dead_code, reason = "not implemented yet")]
    roots: Vec<StructureElementId>,
}

impl StructureTree {
    /// Whether nothing is tagged.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.elements.is_empty()
    }

    /// Appends `element` below `parent`, or at the top level.
    #[expect(unused_variables, reason = "not implemented yet")]
    pub fn add(
        &mut self,
        parent: Option<StructureElementId>,
        element: StructureElement,
    ) -> StructureElementId {
        todo!("store the element and link it to its parent")
    }

    /// Appends content to `element`, in reading order.
    #[expect(unused_variables, reason = "not implemented yet")]
    pub fn attach(&mut self, element: StructureElementId, content: StructureContent) {
        todo!("append the content to the element")
    }
}

impl ToPdfObject for StructureTree {
    #[expect(unused_variables, reason = "not implemented yet")]
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write the elements, the role map and the parent tree")
    }
}
