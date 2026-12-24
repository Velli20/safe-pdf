//! Errors raised while building or saving a document.

use std::io;

use pdf_encryption::EncryptionError;
use pdf_filter::error::FilterError;
use pdf_font::FontError;
use pdf_graphics::ImageError;
use pdf_object_reader::{BoxedError, ObjectReadError, object_id::ObjectId};
use thiserror::Error;

use crate::conformance::ConformanceIssue;

/// A result returned by PDF writing operations.
pub type WriteResult<T> = Result<T, WriteError>;

/// Errors raised while building or saving a document.
#[derive(Debug, Error)]
pub enum WriteError {
    /// The output could not be written.
    #[error("failed to write the document: {0}")]
    Io(#[from] io::Error),
    /// An object of the document being edited could not be read.
    #[error(transparent)]
    ObjectRead(#[from] ObjectReadError),
    /// A font program could not be loaded, measured or subset.
    #[error(transparent)]
    Font(#[from] FontError),
    /// Stream data could not be encoded.
    #[error(transparent)]
    Filter(#[from] FilterError),
    /// Pixel data does not match its declared dimensions.
    #[error(transparent)]
    Image(#[from] ImageError),
    /// An image file is not of the format it was added as.
    #[error("malformed {format} image")]
    MalformedImage {
        /// The expected format.
        format: &'static str,
    },
    /// An object could not be encrypted.
    #[error(transparent)]
    Encryption(#[from] EncryptionError),
    /// The host's signer failed.
    #[error("signing failed: {0}")]
    Signing(#[source] BoxedError),
    /// The signer returned more bytes than it reserved.
    #[error("signature is {actual} bytes long but only {reserved} were reserved")]
    SignatureTooLong {
        /// Bytes reserved in the file.
        reserved: usize,
        /// Bytes the signer returned.
        actual: usize,
    },
    /// The document breaks a standard it was to be saved as; nothing was written.
    #[error("the document breaks {} conformance requirements", .0.len())]
    Conformance(Vec<ConformanceIssue>),
    /// Every object number is taken.
    #[error("the document has too many objects")]
    TooManyObjects,
    /// A reserved object was never given a value.
    #[error("object {0:?} was reserved but never filled")]
    UnfilledObject(ObjectId),
    /// A reference names no font of this document.
    #[error("object {0:?} is not a font of this document")]
    UnknownFont(ObjectId),
    /// The page index is past the end of the document.
    #[error("the document has no page at index {0}")]
    PageOutOfRange(usize),
    /// PDF has no syntax for infinities and NaN.
    #[error("a number is not finite")]
    NonFiniteNumber,
    /// The edited file's cross-reference data was recovered, so an incremental update has
    /// no section to follow. The document can still be rewritten.
    #[error("the source file is damaged and cannot be updated incrementally")]
    NoCrossReferenceSection,
}
