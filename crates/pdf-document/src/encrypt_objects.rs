//! Reads the encryption dictionary before the document's objects are loaded.
//!
//! Decrypting objects requires the encryption dictionary, so it cannot come from the
//! regular object loader. Its entries, such as `/CF` and the crypt filters inside it,
//! may still be indirect objects. This module parses each uncompressed object a decoder
//! asks for directly from its cross-reference offset.

use std::collections::BTreeMap;

use bytes::Bytes;

use crate::diagnostic::{PdfReadDiagnostic, PdfReadDiagnosticKind};
use crate::error::PdfReaderError;
use pdf_encryption::EncryptDictionary;
use pdf_object_reader::{
    EmptySource, ObjectReader, ObjectSource, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_object::PdfObject,
};
use pdf_parser::{error::ParserError, indirect_object::IndirectValue, parser::PdfParser};
use pdf_xref::cross_reference_table::CrossReferenceEntryType;

/// Parses the objects of the encryption dictionary on demand, without decrypting them.
pub(crate) struct EncryptObjectSource<'a> {
    entries: &'a BTreeMap<u32, CrossReferenceEntryType>,
    input: &'a Bytes,
}

impl<'a> EncryptObjectSource<'a> {
    /// Creates a source over the document's cross-reference entries.
    pub(crate) fn new(
        entries: &'a BTreeMap<u32, CrossReferenceEntryType>,
        input: &'a Bytes,
    ) -> Self {
        Self { entries, input }
    }

    /// Resolves the trailer's `/Encrypt` value and decodes it without decrypting it.
    ///
    /// An `/Encrypt` object that is absent or cannot be parsed is reported as a
    /// diagnostic and yields `None`, so the document is read as unencrypted. A
    /// dictionary that parses but cannot be decoded is fatal.
    pub(crate) fn load_dictionary(
        &self,
        encrypt: ObjectVariant,
        diagnostics: &mut Vec<PdfReadDiagnostic>,
    ) -> Result<Option<EncryptDictionary>, PdfReaderError> {
        let dictionary = match encrypt {
            ObjectVariant::Reference(identifier) => match self.parse_object(identifier.number) {
                Ok(Some(object)) => object,
                Ok(None) => {
                    diagnostics.push(PdfReadDiagnostic::new(
                        PdfReadDiagnosticKind::MalformedEncryption,
                        None,
                        Some(identifier),
                        "encryption dictionary object is missing",
                    ));
                    return Ok(None);
                }
                Err(error) => {
                    diagnostics.push(PdfReadDiagnostic::new(
                        PdfReadDiagnosticKind::MalformedEncryption,
                        None,
                        Some(identifier),
                        error,
                    ));
                    return Ok(None);
                }
            },
            object => object,
        };
        Ok(Some(
            ObjectReader::new(self).read::<EncryptDictionary>(&dictionary)?,
        ))
    }

    /// Parses the uncompressed indirect object `number` at its cross-reference offset.
    ///
    /// Returns `None` when the cross-reference table has no uncompressed entry for it.
    /// A stream body is bounded by a direct `/Length`; an indirect one is not resolved,
    /// and the body ends at `endstream` instead. Encryption entries never read stream
    /// bodies, and resolving the length here could recurse into the same stream.
    fn parse_object(&self, number: u32) -> Result<Option<ObjectVariant>, ParserError> {
        let Some(byte_offset) = self
            .entries
            .get(&number)
            .and_then(CrossReferenceEntryType::byte_offset)
        else {
            return Ok(None);
        };
        let mut parser = PdfParser::from(self.input.as_ref()).at_offset(byte_offset)?;
        let identifier = parser.parse_indirect_object_id().ok_or(
            ParserError::ExpectedIndirectObjectDeclaration {
                position: byte_offset,
            },
        )?;
        let object = match parser.parse_indirect_object_value(identifier)? {
            IndirectValue::Object(object) => object,
            IndirectValue::Stream(header) => {
                let length = match header.length() {
                    None | Some(ObjectVariant::Reference(_)) => None,
                    Some(length) => ObjectReader::new(EmptySource).read::<Option<usize>>(length)?,
                };
                let body = parser.recover_stream_body(length)?;
                header.into_stream_in(self.input, body)?
            }
        };
        Ok(Some(object))
    }
}

impl ObjectSource for EncryptObjectSource<'_> {
    type Error = ParserError;

    fn read_object(&self, object_id: ObjectId) -> Result<Option<PdfObject>, Self::Error> {
        Ok(self.parse_object(object_id.number)?.map(PdfObject::new))
    }
}
