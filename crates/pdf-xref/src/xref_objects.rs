//! The object reads cross-reference building makes before any table exists.

use std::ops::Range;

use bytes::Bytes;
use pdf_object_reader::{
    EmptySource, ObjectReader, ReadResult, dictionary::Dictionary, object_variant::ObjectVariant,
    pdf_name::PdfName,
};
use pdf_parser::indirect_object::StreamHeader;

use crate::{
    error::XrefError,
    trailer::Trailer,
    xref_stream::{XrefStreamEntries, XrefStreamSection},
};

/// Reads direct values, and cross-reference streams, while a table is built.
///
/// No indirect object can be loaded yet, so references read as null and only direct
/// values, such as a stream's `/Length`, are usable.
pub(crate) struct XrefObjects<'input> {
    /// The complete input, whose allocation stream bodies share.
    input: &'input Bytes,
    reader: ObjectReader<EmptySource>,
}

impl<'input> XrefObjects<'input> {
    /// Creates a reader over `input` with no indirect objects.
    pub(crate) fn new(input: &'input Bytes) -> Self {
        Self {
            input,
            reader: ObjectReader::new(EmptySource),
        }
    }

    /// Reads a stream's `/Length`, which must be direct.
    pub(crate) fn length(&self, header: &StreamHeader) -> ReadResult<usize> {
        self.reader.required(header.dictionary(), b"Length")
    }

    /// Returns whether a dictionary's `/Type` is the name `type_name`.
    pub(crate) fn has_type(&self, dictionary: &Dictionary, type_name: &[u8]) -> bool {
        self.reader
            .required::<PdfName>(dictionary, b"Type")
            .is_ok_and(|name| name.as_bytes() == type_name)
    }

    /// Reads a trailer's byte-offset link, such as `/Prev`; a missing or null one is absent.
    pub(crate) fn trailer_offset(
        &self,
        trailer: &Trailer,
        key: &[u8],
    ) -> ReadResult<Option<usize>> {
        Ok(self
            .reader
            .optional::<Option<usize>>(&trailer.dictionary, key)?
            .flatten())
    }

    /// Reads a stream header and the input range of its encoded body as a cross-reference
    /// stream section, moving the stream dictionary into the section's trailer.
    ///
    /// The stream shares the input's allocation. Returns `None` only if the header does not
    /// produce a stream object.
    ///
    /// # Errors
    ///
    /// Returns an error if `body` lies outside the input.
    pub(crate) fn read_xref_stream(
        &self,
        header: StreamHeader,
        body: Range<usize>,
    ) -> Result<Option<XrefStreamSection>, XrefError> {
        let stream = header.into_stream_in(self.input, body)?;
        let entries = self
            .reader
            .read(&stream)
            .map(|XrefStreamEntries(entries)| entries);
        let ObjectVariant::Stream(stream) = stream else {
            return Ok(None);
        };
        Ok(Some(XrefStreamSection {
            entries,
            trailer: Trailer::new(Box::new(stream.dictionary), None),
        }))
    }
}
