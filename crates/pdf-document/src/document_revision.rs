//! The objects of a file as one of its revisions had them.

use std::collections::BTreeMap;

use pdf_object_collection::object_collection::ObjectCollection;
use pdf_object_reader::ObjectReader;
use pdf_parser::error::ParserError;
use pdf_xref::{
    cross_reference_table::{CrossReferenceEntryType, CrossReferenceTable},
    trailer::Trailer,
    xref_builder::XrefBuilder,
};

use crate::{
    document_origin::DocumentOrigin, encryption_context::EncryptionContext, error::PdfReaderError,
    object_loader::ObjectLoader,
};

/// The objects that the beginning of a file defines on its own.
///
/// Updates are appended to a file, so what comes before one is a complete file: the document as
/// it was then. Pages and other content are not decoded.
pub struct DocumentRevision {
    /// The objects of the revision.
    pub objects: ObjectReader<ObjectCollection>,
    /// The newest trailer of the revision.
    pub trailer: Trailer,
    /// Whether every object could be read, and all cross-reference sections were where the file
    /// declares them. Other software can see another document in a file where this is not so.
    pub is_intact: bool,
    /// Where the objects are.
    entries: BTreeMap<u32, CrossReferenceEntryType>,
}

impl DocumentRevision {
    /// Reads the first `length` bytes of the file `origin`, decrypting them with its key.
    ///
    /// # Errors
    /// Fails when the file is shorter, or the bytes are no file on their own.
    pub fn read(origin: &DocumentOrigin, length: usize) -> Result<Self, PdfReaderError> {
        if length > origin.bytes().len() {
            return Err(ParserError::UnexpectedEndOfFile.into());
        }
        let input = origin.bytes().slice(..length);
        let CrossReferenceTable { entries, trailer } = XrefBuilder::new(&input).build()?;
        let encryption = origin
            .decryptor()
            .map(|decryptor| EncryptionContext::continuing(decryptor.clone(), &trailer));
        let mut diagnostics = Vec::new();
        let objects =
            ObjectLoader::new(&entries, &input, encryption.as_ref(), &mut diagnostics).load()?;
        Ok(Self {
            objects: ObjectReader::new(objects),
            is_intact: diagnostics.is_empty() && trailer.offset.is_some(),
            trailer,
            entries,
        })
    }

    /// Where in the file the object `number` starts; `None` when there is no such object, or it
    /// is packed in an object stream.
    #[must_use]
    pub fn object_offset(&self, number: u32) -> Option<usize> {
        self.entries.get(&number)?.byte_offset()
    }
}
