//! Embedded files.

use bytes::Bytes;
use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    error::WriteResult, object_store::ObjectStore, pdf_date::PdfDate, to_pdf_object::ToPdfObject,
};

/// How an embedded file relates to the document, which PDF/A-3 and e-invoices declare.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AttachmentRelationship {
    /// The file the document was made from.
    Source,
    /// Data behind a figure or table.
    Data,
    /// Another representation of the content.
    Alternative,
    /// Additional material.
    Supplement,
    /// Not stated.
    #[default]
    Unspecified,
}

/// A file embedded in the document.
#[derive(Debug, Clone, PartialEq)]
pub struct Attachment {
    /// The file name.
    pub file_name: String,
    /// The media type, such as `text/xml`.
    pub media_type: String,
    /// The file's contents.
    pub data: Bytes,
    /// A description for the reader.
    pub description: Option<String>,
    /// How the file relates to the document.
    pub relationship: AttachmentRelationship,
    /// When the file was last changed.
    pub modified: Option<PdfDate>,
}

impl ToPdfObject for Attachment {
    #[expect(unused_variables, reason = "not implemented yet")]
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write the file specification and its embedded file stream")
    }
}
