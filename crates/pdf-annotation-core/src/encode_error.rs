//! Errors of encoding annotations as PDF objects.

use pdf_object_writer::ObjectWriteError;
use thiserror::Error;

/// A part of an annotation was read from a document and is of a kind that is not retained in
/// full.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum AnnotationEncodeError {
    /// An action or destination lacks what a viewer needs to follow it.
    #[error("{0} cannot be written")]
    IncompleteAction(&'static str),
    /// The value of a field is not retained.
    #[error("the field's value cannot be written")]
    IncompleteFieldValue,
}

impl From<AnnotationEncodeError> for ObjectWriteError {
    fn from(error: AnnotationEncodeError) -> Self {
        Self::Encode(Box::new(error))
    }
}
