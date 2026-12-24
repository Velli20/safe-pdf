//! PDF syntax for objects.

use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_string::PdfString, stream::StreamObject,
};

use crate::error::WriteResult;

/// Writes objects in PDF syntax: the inverse of the parser.
pub struct ObjectSerializer<'a> {
    /// The bytes written so far.
    output: &'a mut Vec<u8>,
}

impl<'a> ObjectSerializer<'a> {
    /// Creates a serializer appending to `output`.
    pub fn new(output: &'a mut Vec<u8>) -> Self {
        Self { output }
    }

    /// Writes `object` between `n g obj` and `endobj`.
    ///
    /// # Errors
    /// Fails for a value PDF cannot represent.
    pub fn write_indirect_object(
        &mut self,
        id: ObjectId,
        object: &ObjectVariant,
    ) -> WriteResult<()> {
        todo!("write the object header, the value and endobj")
    }

    /// Writes a direct object, separated from the preceding token where syntax needs it.
    ///
    /// # Errors
    /// Fails for a non-finite number, and for the trailer, cross-reference and end-of-file
    /// variants, which are file structure rather than objects.
    pub fn write_object(&mut self, object: &ObjectVariant) -> WriteResult<()> {
        todo!("dispatch on the variant")
    }

    /// Writes a dictionary.
    fn write_dictionary(&mut self, dictionary: &Dictionary) -> WriteResult<()> {
        todo!("write << /Key value ... >>")
    }

    /// Writes a name, literal string or hexadecimal string with the escapes it needs.
    fn write_string(&mut self, string: &PdfString) {
        todo!("escape by string kind")
    }

    /// Writes a stream.
    ///
    /// A stream read from a file may hold decoded data while its dictionary still names
    /// the filters that were removed. When `filters_applied` is set, `/Filter` and
    /// `/DecodeParms` must be dropped, and `/Length` always follows the data written.
    fn write_stream(&mut self, stream: &StreamObject) -> WriteResult<()> {
        todo!("write the corrected dictionary, stream, the data and endstream")
    }
}
