//! Marked content of pages.

use pdf_object_reader::object_id::ObjectId;

/// Content of a page that belongs to a structure element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MarkedContent {
    /// The page.
    pub page: ObjectId,
    /// The marked-content identifier on that page.
    pub identifier: u32,
}
