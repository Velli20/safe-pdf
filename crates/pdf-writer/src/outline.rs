//! Bookmarks.

use pdf_annotation_core::pdf_data::AnnotationDestination;
use pdf_object_reader::object_variant::ObjectVariant;

use crate::{error::WriteResult, object_store::ObjectStore, to_pdf_object::ToPdfObject};

/// The bookmarks of a document.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outline {
    /// The top-level bookmarks.
    pub items: Vec<OutlineItem>,
}

/// One bookmark.
#[derive(Debug, Clone, PartialEq)]
pub struct OutlineItem {
    /// The text shown.
    pub title: String,
    /// Where it leads.
    pub destination: AnnotationDestination,
    /// Whether its children are shown when the document opens.
    pub expanded: bool,
    /// The bookmarks below it.
    pub children: Vec<OutlineItem>,
}

impl ToPdfObject for Outline {
    #[expect(unused_variables, reason = "not implemented yet")]
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write the items as linked lists of indirect objects")
    }
}
