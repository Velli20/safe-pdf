//! Errors raised while writing content streams.

use pdf_filter::error::FilterError;
use pdf_image::PdfImageError;
use pdf_object_writer::ObjectWriteError;
use thiserror::Error;

/// Errors raised while writing the operators of a content stream.
#[derive(Debug, Error)]
pub enum ContentEncodeError {
    /// An operand could not be written.
    #[error(transparent)]
    Object(#[from] ObjectWriteError),
    /// An inline image cannot be written so that it looks the same.
    #[error("an inline image cannot be written: {0}")]
    InlineImage(#[from] PdfImageError),
    /// The data of an inline image could not be compressed.
    #[error(transparent)]
    Filter(#[from] FilterError),
}
