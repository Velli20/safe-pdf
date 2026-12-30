//! Descriptive metadata.

use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ReadResult, dictionary::Dictionary,
};
use pdf_object_writer::{DictionaryEncoder, ObjectStore, TextString};

use crate::{
    decoded_text::DecodedText, error::WriteResult, pdf_date::PdfDate, text_list::TextList,
};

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

impl DocumentMetadata {
    /// The information dictionary `entries` changed to say what this does, except for the
    /// language, which it has no entry for. Entries that metadata has no field for, such as
    /// `/Producer`, are kept.
    ///
    /// # Errors
    /// Fails when a value cannot be encoded.
    pub(crate) fn update_information(
        &self,
        entries: Dictionary,
        objects: &mut ObjectStore,
    ) -> WriteResult<Dictionary> {
        let mut entries = DictionaryEncoder::extending(entries, objects);
        entries.replace(b"Title", self.title.as_deref().map(TextString))?;
        entries.replace(b"Author", TextList::joining(&self.authors))?;
        entries.replace(b"Subject", self.subject.as_deref().map(TextString))?;
        entries.replace(b"Keywords", TextList::joining(&self.keywords))?;
        entries.replace(b"Creator", self.creator.as_deref().map(TextString))?;
        entries.replace(b"CreationDate", self.created)?;
        entries.replace(b"ModDate", self.modified)?;
        Ok(entries.into_dictionary())
    }
}

/// Reads an information dictionary, which does not state the language. Damaged entries are left
/// out.
impl FromPdfObject for DocumentMetadata {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut entries = context.dictionary()?;
        let title = entries.lenient(b"Title");
        let authors: Option<TextList> = entries.lenient(b"Author");
        let subject = entries.lenient(b"Subject");
        let keywords: Option<TextList> = entries.lenient(b"Keywords");
        let creator = entries.lenient(b"Creator");
        Ok(Self {
            title: title.map(|DecodedText(title)| title),
            authors: authors.map_or_else(Vec::new, |authors| authors.texts()),
            subject: subject.map(|DecodedText(subject)| subject),
            keywords: keywords.map_or_else(Vec::new, |keywords| keywords.texts()),
            creator: creator.map(|DecodedText(creator)| creator),
            language: None,
            created: entries.lenient(b"CreationDate"),
            modified: entries.lenient(b"ModDate"),
        })
    }
}
