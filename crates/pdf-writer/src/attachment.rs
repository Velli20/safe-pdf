//! Embedded files.

use bytes::Bytes;
use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    dictionary_encoder::DictionaryEncoder,
    error::WriteResult,
    object_store::ObjectStore,
    pdf_date::PdfDate,
    to_pdf_object::{TextString, ToPdfObject},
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
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let file = objects.add(&EmbeddedFile(self))?;
        let mut files = DictionaryEncoder::new(objects);
        files.entry(b"F", &file)?;
        files.entry(b"UF", &file)?;
        let files = files.finish();

        let file_name = TextString(&self.file_name);
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"Filespec");
        dictionary.entry(b"F", &file_name)?;
        dictionary.entry(b"UF", &file_name)?;
        dictionary.object(b"EF", files);
        dictionary.name(b"AFRelationship", self.relationship.pdf_name());
        dictionary.optional(
            b"Desc",
            self.description.as_deref().map(TextString).as_ref(),
        )?;
        Ok(dictionary.finish())
    }
}

impl AttachmentRelationship {
    /// The name PDF gives the relationship.
    fn pdf_name(self) -> &'static [u8] {
        match self {
            Self::Source => b"Source",
            Self::Data => b"Data",
            Self::Alternative => b"Alternative",
            Self::Supplement => b"Supplement",
            Self::Unspecified => b"Unspecified",
        }
    }
}

/// The stream with an attachment's contents.
struct EmbeddedFile<'a>(&'a Attachment);

impl ToPdfObject for EmbeddedFile<'_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let Self(attachment) = self;
        let modified = attachment.modified.map(PdfDate::to_pdf_date);
        let mut parameters = DictionaryEncoder::new(objects);
        parameters.entry(b"Size", &i64::try_from(attachment.data.len())?)?;
        parameters.optional(b"ModDate", modified.as_deref().map(TextString).as_ref())?;
        let parameters = parameters.finish();

        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"EmbeddedFile");
        dictionary.name(b"Subtype", attachment.media_type.as_bytes());
        dictionary.object(b"Params", parameters);
        Ok(dictionary.finish_stream(attachment.data.clone()))
    }
}
