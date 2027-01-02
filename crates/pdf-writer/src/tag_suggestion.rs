//! Tags that are suggested for content without any.

use pdf_graphics::rect::Rect;
use pdf_object_reader::object_id::ObjectId;
use pdf_page_content::PageObjectId;
use pdf_structure::{StructureElement, StructureRole};

/// Tags for the content of a document that has none, to be checked by a person.
///
/// [`StructureEditor::suggest_tags`](crate::StructureEditor::suggest_tags) makes them, and
/// [`StructureEditor::apply`](crate::StructureEditor::apply) writes them. In between, elements can
/// be changed, moved and removed, and images given alternative texts.
#[derive(Debug, Clone, Default)]
pub struct TagSuggestion {
    /// The top-level elements, in reading order.
    pub elements: Vec<SuggestedElement>,
    /// What is not to be read.
    pub artifacts: Vec<SuggestedArtifacts>,
}

/// An element for content of one page.
#[derive(Debug, Clone)]
pub struct SuggestedElement {
    /// What it is.
    pub role: StructureRole,
    /// The index of the page that it is on.
    pub page: usize,
    /// Where it is on the page; `None` when it cannot be seen.
    pub bounds: Option<Rect>,
    /// What is read out instead of the content. Images are suggested without one, since a program
    /// cannot tell what they show.
    pub alternative_text: Option<String>,
    /// What is in it, in reading order.
    pub content: Vec<SuggestedContent>,
}

/// Something in a suggested element.
#[derive(Debug, Clone)]
pub enum SuggestedContent {
    /// Objects that the page draws, read in the order they are drawn in.
    Objects(Vec<PageObjectId>),
    /// An annotation of the page, such as a link.
    Annotation(ObjectId),
    /// Another element.
    Element(SuggestedElement),
}

/// Objects of a page that are decoration, such as rules and page numbers.
#[derive(Debug, Clone)]
pub struct SuggestedArtifacts {
    /// The index of the page.
    pub page: usize,
    /// The objects.
    pub objects: Vec<PageObjectId>,
}

impl SuggestedElement {
    /// The element without its content.
    pub(crate) fn to_element(&self) -> StructureElement {
        let mut element = StructureElement::new(self.role.clone());
        element.alternative_text.clone_from(&self.alternative_text);
        element
    }

    /// Every object in it and in the elements in it.
    pub(crate) fn objects(&self) -> Vec<PageObjectId> {
        let mut objects = Vec::new();
        for content in &self.content {
            match content {
                SuggestedContent::Objects(own) => objects.extend(own),
                SuggestedContent::Annotation(_) => {}
                SuggestedContent::Element(child) => objects.extend(child.objects()),
            }
        }
        objects
    }

    /// Whether an annotation is in it or in an element in it.
    pub(crate) fn has_annotation(&self) -> bool {
        self.content.iter().any(|content| match content {
            SuggestedContent::Objects(_) => false,
            SuggestedContent::Annotation(_) => true,
            SuggestedContent::Element(child) => child.has_annotation(),
        })
    }
}
