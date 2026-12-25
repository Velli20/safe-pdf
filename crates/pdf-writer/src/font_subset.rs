//! Embedding of font programs.

use pdf_font_subset::{FontSubset, SubsetFormat};
use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    dictionary_encoder::DictionaryEncoder, error::WriteResult, object_store::ObjectStore,
    to_pdf_object::ToPdfObject,
};

impl ToPdfObject for FontSubset {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        match self.format {
            SubsetFormat::TrueType => {
                dictionary.entry(b"Length1", &i64::try_from(self.data.len())?)?;
            }
            SubsetFormat::Cff => dictionary.name(b"Subtype", b"CIDFontType0C"),
        }
        Ok(dictionary.finish_stream(self.data.clone()))
    }
}
