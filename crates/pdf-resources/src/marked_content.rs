//! Property lists of marked content.

use pdf_object_reader::{FromPdfObject, ObjectAccess, ObjectContext, ReadResult};

/// What the property list of marked content says about it. What is damaged is left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MarkedContentEntries {
    /// The identifier that leads to the structure element the content belongs to.
    pub identifier: Option<u32>,
    /// The text the content stands for.
    pub actual_text: Option<String>,
    /// A description read out instead of the content.
    pub alternative_text: Option<String>,
    /// What an abbreviation stands for.
    pub expansion: Option<String>,
    /// The natural language.
    pub language: Option<String>,
}

impl FromPdfObject for MarkedContentEntries {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut dictionary = context.dictionary()?;
        Ok(Self {
            identifier: dictionary.lenient(b"MCID"),
            actual_text: dictionary.lenient(b"ActualText"),
            alternative_text: dictionary.lenient(b"Alt"),
            expansion: dictionary.lenient(b"E"),
            language: dictionary.lenient(b"Lang"),
        })
    }
}
