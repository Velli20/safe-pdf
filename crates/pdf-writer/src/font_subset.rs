//! Embedding of font programs.

use pdf_font_subset::{FontSubset, SubsetFormat};
use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    dictionary_encoder::DictionaryEncoder, object_store::ObjectStore,
    object_write_error::ObjectWriteResult, to_pdf_object::ToPdfObject,
};

/// A font program as a stream.
pub(crate) struct FontFile<'a>(pub(crate) &'a FontSubset);

impl ToPdfObject for FontFile<'_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let Self(subset) = self;
        let mut dictionary = DictionaryEncoder::new(objects);
        match subset.format {
            SubsetFormat::TrueType => {
                dictionary.entry(b"Length1", &i64::try_from(subset.data.len())?)?;
            }
            SubsetFormat::Cff => dictionary.name(b"Subtype", b"CIDFontType0C"),
        }
        Ok(dictionary.finish_stream(subset.data.clone()))
    }
}
