//! Functions that blend two colors.

use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    dictionary_encoder::DictionaryEncoder, object_store::ObjectStore,
    object_write_error::ObjectWriteResult, to_pdf_object::ToPdfObject,
};

/// A function from 0..1 to the values between `start` and `end`, which have equal lengths.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LinearFunction<'a> {
    /// The values at 0.
    pub(crate) start: &'a [f32],
    /// The values at 1.
    pub(crate) end: &'a [f32],
}

impl ToPdfObject for LinearFunction<'_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.entry(b"FunctionType", &2)?;
        dictionary.entry(b"Domain", [0, 1].as_slice())?;
        dictionary.entry(b"C0", self.start)?;
        dictionary.entry(b"C1", self.end)?;
        dictionary.entry(b"N", &1)?;
        Ok(dictionary.finish())
    }
}
