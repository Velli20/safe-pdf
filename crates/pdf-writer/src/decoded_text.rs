//! Text read from text strings.

use std::sync::Arc;

use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ObjectReadError, ReadResult, text_string,
};

/// The text of a text string, whose written form is
/// [`TextString`](pdf_object_writer::TextString).
pub(crate) struct DecodedText(pub(crate) String);

impl FromPdfObject for DecodedText {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let bytes: Arc<[u8]> = context.decode()?;
        text_string::decode(&bytes)
            .map(Self)
            .map_err(|source| ObjectReadError::Decode {
                target: "text string",
                source: Box::new(source),
            })
    }
}
