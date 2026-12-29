//! The information dictionary, which described documents before metadata streams did.

use std::mem;

use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ReadResult, dictionary::Dictionary,
    object_variant::ObjectVariant,
};
use pdf_object_writer::{
    DictionaryEncoder, ObjectStore, ObjectWriteResult, TextString, ToPdfObject,
};

use crate::{
    decoded_text::DecodedText, error::WriteResult, metadata::DocumentMetadata, text_list::TextList,
};

/// The entries that [`DocumentMetadata`] has fields for.
const DESCRIBED_KEYS: [&[u8]; 7] = [
    b"Title",
    b"Author",
    b"Subject",
    b"Keywords",
    b"Creator",
    b"CreationDate",
    b"ModDate",
];

/// The information dictionary of an existing document.
#[derive(Debug, Clone, Default)]
pub(crate) struct InformationDictionary {
    /// The entries, including those [`DocumentMetadata`] does not represent.
    entries: Dictionary,
}

impl InformationDictionary {
    /// Makes the dictionary say what `metadata` does. Entries that metadata has no field for,
    /// such as `/Producer`, are kept.
    ///
    /// # Errors
    /// Fails when a value cannot be encoded.
    pub(crate) fn describe(
        &mut self,
        metadata: &DocumentMetadata,
        objects: &mut ObjectStore,
    ) -> WriteResult<()> {
        let mut kept = mem::take(&mut self.entries);
        for key in DESCRIBED_KEYS {
            kept.take(key);
        }
        let mut entries = DictionaryEncoder::extending(kept, objects);
        entries.optional(b"Title", metadata.title.as_deref().map(TextString))?;
        entries.optional(b"Author", TextList::joining(&metadata.authors))?;
        entries.optional(b"Subject", metadata.subject.as_deref().map(TextString))?;
        entries.optional(b"Keywords", TextList::joining(&metadata.keywords))?;
        entries.optional(b"Creator", metadata.creator.as_deref().map(TextString))?;
        entries.optional(b"CreationDate", metadata.created)?;
        entries.optional(b"ModDate", metadata.modified)?;
        self.entries = entries.into_dictionary();
        Ok(())
    }
}

impl FromPdfObject for InformationDictionary {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let entries = context.decode()?;
        Ok(Self { entries })
    }
}

impl ToPdfObject for InformationDictionary {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        Ok(ObjectVariant::Dictionary(self.entries.clone()))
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
