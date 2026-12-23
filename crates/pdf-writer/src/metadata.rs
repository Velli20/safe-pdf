//! Descriptive metadata.

use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    conformance::Conformance, encode::ToPdfObject, error::WriteResult, object_store::ObjectStore,
};

/// A date and time with its offset from UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PdfDate {
    /// The year.
    pub year: u16,
    /// The month, from 1.
    pub month: u8,
    /// The day of the month, from 1.
    pub day: u8,
    /// The hour, from 0 to 23.
    pub hour: u8,
    /// The minute.
    pub minute: u8,
    /// The second.
    pub second: u8,
    /// Minutes ahead of UTC.
    pub utc_offset_minutes: i16,
}

/// What a document says about itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocumentMetadata {
    /// The title. PDF/UA requires one.
    pub title: Option<String>,
    /// The authors.
    pub authors: Vec<String>,
    /// The subject.
    pub subject: Option<String>,
    /// The keywords.
    pub keywords: Vec<String>,
    /// The application the content was made with.
    pub creator: Option<String>,
    /// The natural language, such as `en-US`. PDF/UA requires one.
    pub language: Option<String>,
    /// When the document was created.
    pub created: Option<PdfDate>,
    /// When the document was last changed.
    pub modified: Option<PdfDate>,
}

/// The metadata stream of a document.
#[derive(Debug, Clone)]
pub struct XmpPacket {
    /// The XML packet.
    xml: Vec<u8>,
}

impl XmpPacket {
    /// Writes `metadata`, declaring the standards the document meets.
    #[must_use]
    pub fn new(metadata: &DocumentMetadata, conformance: &[Conformance]) -> Self {
        todo!("write Dublin Core, XMP and PDF properties and the pdfaid and pdfuaid schemas")
    }
}

impl ToPdfObject for XmpPacket {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write an uncompressed /Metadata stream")
    }
}
