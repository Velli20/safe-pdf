//! Marked content of pages.

use pdf_object_reader::object_id::ObjectId;

/// Content drawn on a page that belongs to a structure element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MarkedContent {
    /// The page.
    pub page: ObjectId,
    /// The form XObject whose content it is, unless it is that of the page itself. Only the
    /// content of pages can be added to a document.
    pub form: Option<ObjectId>,
    /// The marked-content identifier in that content.
    pub identifier: u32,
}

impl MarkedContent {
    /// The object whose content it is: a page or form.
    #[must_use]
    pub fn container(&self) -> ObjectId {
        self.form.unwrap_or(self.page)
    }
}
