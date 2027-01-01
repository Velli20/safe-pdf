//! Errors raised while changing the object trees of a document.

use pdf_object_reader::ObjectReadError;
use pdf_object_writer::ObjectWriteError;
use thiserror::Error;

/// A result returned by changes to a document.
pub type DocumentEditResult<T> = Result<T, DocumentEditError>;

/// Errors raised while changing the object trees of a document.
#[derive(Debug, Error)]
pub enum DocumentEditError {
    /// A value could not be encoded as an object.
    #[error(transparent)]
    ObjectWrite(#[from] ObjectWriteError),
    /// An object of the document could not be read.
    #[error(transparent)]
    ObjectRead(#[from] ObjectReadError),
    /// A place was to be given a name that links to another place of the document use.
    #[error("another destination has the name {0:?}")]
    DestinationNameTaken(String),
    /// Another field or group has the name that a field was to get.
    #[error("another field or group has the name {0:?}")]
    FieldNameTaken(String),
    /// A field was to lose an entry that a group above it still states.
    #[error("the field {0:?} would take a value or limit from its group")]
    InheritedFieldEntry(String),
    /// The number of pages does not fit in an integer.
    #[error("the document has too many pages")]
    TooManyPages,
}
