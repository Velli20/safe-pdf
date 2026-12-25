//! The file a document was read from, kept so an updated revision can be written.

use bytes::Bytes;
use pdf_encryption::DocumentDecryptor;
use pdf_object_reader::trailer::Trailer;

/// The source file of a document, with the parts of its structure that decoding the
/// document does not otherwise retain.
pub struct DocumentOrigin {
    /// The complete source file, shared with the stream bodies sliced out of it.
    bytes: Bytes,
    /// The newest trailer, including its `/Encrypt` entry.
    trailer: Trailer,
    /// The highest object number the cross-reference table declares, free entries included.
    highest_object_number: u32,
    /// The authenticated decryptor, absent when strings and streams are stored unencrypted.
    decryptor: Option<DocumentDecryptor>,
}

impl DocumentOrigin {
    /// Records the file a document was read from.
    pub(crate) fn new(
        bytes: Bytes,
        trailer: Trailer,
        highest_object_number: u32,
        decryptor: Option<DocumentDecryptor>,
    ) -> Self {
        Self {
            bytes,
            trailer,
            highest_object_number,
            decryptor,
        }
    }

    /// The complete source file.
    #[must_use]
    pub fn bytes(&self) -> &Bytes {
        &self.bytes
    }

    /// The newest trailer, including its `/Encrypt` entry.
    ///
    /// Its offset is `None` when a cross-reference section was not usable where the file
    /// declares it; an incremental update then has no section to name in `/Prev`. Wrong object
    /// offsets inside a usable section are repaired while reading and do not clear it.
    #[must_use]
    pub fn trailer(&self) -> &Trailer {
        &self.trailer
    }

    /// The highest object number in use or free; new objects are numbered above it.
    #[must_use]
    pub fn highest_object_number(&self) -> u32 {
        self.highest_object_number
    }

    /// The authenticated decryptor, or `None` when strings and streams are unencrypted.
    #[must_use]
    pub fn decryptor(&self) -> Option<&DocumentDecryptor> {
        self.decryptor.as_ref()
    }
}
