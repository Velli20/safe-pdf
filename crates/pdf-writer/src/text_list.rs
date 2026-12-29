//! Several texts in one text string.

use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ReadResult, object_variant::ObjectVariant,
};
use pdf_object_writer::{ObjectStore, ObjectWriteResult, TextString, ToPdfObject};

use crate::decoded_text::DecodedText;

/// Texts that are stored as one, separated by semicolons.
///
/// Commas do not separate texts, since they are also part of names such as `Doe, Jane`.
pub(crate) struct TextList {
    /// The texts with their separators.
    joined: String,
}

impl TextList {
    /// Joins `texts`; `None` when there are none.
    pub(crate) fn joining(texts: &[String]) -> Option<Self> {
        (!texts.is_empty()).then(|| Self {
            joined: texts.join("; "),
        })
    }

    /// The texts with their separators.
    pub(crate) fn as_str(&self) -> &str {
        &self.joined
    }

    /// The separate texts, without empty ones.
    pub(crate) fn texts(&self) -> Vec<String> {
        self.joined
            .split(';')
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
            .collect()
    }
}

impl FromPdfObject for TextList {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let DecodedText(joined) = context.decode()?;
        Ok(Self { joined })
    }
}

impl ToPdfObject for TextList {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        TextString(&self.joined).to_pdf_object(objects)
    }
}
