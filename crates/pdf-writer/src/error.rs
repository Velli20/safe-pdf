//! Error types returned while serializing and writing PDF documents.

use pdf_filter::error::FilterError;
use thiserror::Error;

/// Errors produced by PDF object, cross-reference, and document writers.
#[derive(Debug, Error)]
pub enum WriteError {
    /// An underlying I/O error occurred while writing bytes.
    #[error("I/O error while writing PDF: {0}")]
    Io(#[from] std::io::Error),

    /// Encoding a stream with a PDF filter failed.
    #[error("stream filter encoding failed: {0}")]
    Filter(#[from] FilterError),

    /// A PDF real number was `NaN` or infinite, which PDF syntax cannot represent.
    #[error("cannot serialize non-finite real number: {0}")]
    NonFiniteReal(f64),

    /// An [`ObjectVariant`](pdf_object_reader::object_variant::ObjectVariant) that is
    /// not a serializable PDF value (such as `Trailer`, `CrossReferenceTable`, or
    /// `EndOfFile`) was passed to the object serializer.
    #[error("cannot serialize unsupported PDF object variant: {0}")]
    UnsupportedVariant(&'static str),

    /// The tracked byte offset overflowed `u64`.
    #[error("byte offset overflow while writing PDF")]
    OffsetOverflow,

    /// A stream or cross-reference section was in an invalid state for the requested format.
    #[error("invalid stream state: {0}")]
    InvalidStreamState(String),

    /// An indirect object number was invalid (such as `0` or exceeding `u32::MAX - 1`).
    #[error("invalid indirect object number: {0}")]
    InvalidObjectId(u32),

    /// A numeric value exceeded the range allowed by the PDF format.
    #[error("numeric value overflow: {0}")]
    ValueOverflow(&'static str),

    /// A source page index was out of bounds or its page dictionary could not be copied.
    #[error("invalid source page: {0}")]
    InvalidSourcePage(String),
}
