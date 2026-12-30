//! A layer of a new document: an optional content group with its initial state.

use pdf_object_reader::object_variant::ObjectVariant;
use pdf_object_writer::{
    DictionaryEncoder, ObjectStore, ObjectWriteResult, TextString, ToPdfObject,
};

/// A layer the reader can show or hide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layer {
    /// The name shown to the reader.
    pub name: String,
    /// Whether the layer is shown when the document opens.
    pub visible: bool,
    /// Whether the layer is printed.
    pub printed: bool,
}

impl ToPdfObject for Layer {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut print = DictionaryEncoder::new(objects);
        print.name(b"PrintState", if self.printed { b"ON" } else { b"OFF" });
        let print = print.finish();
        let mut usage = DictionaryEncoder::new(objects);
        usage.object(b"Print", print);
        let usage = usage.finish();

        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"OCG");
        dictionary.entry(b"Name", &TextString(&self.name))?;
        dictionary.object(b"Usage", usage);
        Ok(dictionary.finish())
    }
}
