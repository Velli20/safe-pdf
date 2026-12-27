//! The information dictionary, which described documents before metadata streams did.

use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ReadResult, dictionary::Dictionary,
    object_variant::ObjectVariant,
};

use crate::{
    error::WriteResult,
    metadata::DocumentMetadata,
    object_store::ObjectStore,
    object_write_error::ObjectWriteResult,
    pdf_date::PdfDate,
    to_pdf_object::{TextString, ToPdfObject},
};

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
    /// Fails when a text cannot be encoded.
    pub(crate) fn describe(
        &mut self,
        metadata: &DocumentMetadata,
        objects: &mut ObjectStore,
    ) -> WriteResult<()> {
        let joined = |values: &[String]| (!values.is_empty()).then(|| values.join(", "));
        let mut set = |key: &[u8], value: Option<String>| -> WriteResult<()> {
            self.entries.take(key);
            if let Some(value) = value {
                let value = TextString(&value).to_pdf_object(objects)?;
                self.entries.insert(key, value);
            }
            Ok(())
        };
        set(b"Title", metadata.title.clone())?;
        set(b"Author", joined(&metadata.authors))?;
        set(b"Subject", metadata.subject.clone())?;
        set(b"Keywords", joined(&metadata.keywords))?;
        set(b"Creator", metadata.creator.clone())?;
        set(b"CreationDate", metadata.created.map(PdfDate::to_pdf_date))?;
        set(b"ModDate", metadata.modified.map(PdfDate::to_pdf_date))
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
