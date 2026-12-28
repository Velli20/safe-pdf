//! Errors of stored lists of changes.

use thiserror::Error;

/// Errors raised while storing changes to a document or reading them back.
#[derive(Debug, Error)]
pub enum EditListError {
    /// The data is something else.
    #[error("the data is not a list of changes")]
    NotAnEditList,
    /// The list was stored by an incompatible version of the library or application.
    #[error("the list of changes has the unsupported version {0}")]
    UnsupportedVersion(String),
    /// The changes were made to another file.
    #[error("the changes were made to another file")]
    OtherDocument,
    /// The list was changed or cut off after it was stored.
    #[error("the list of changes is damaged")]
    Damaged,
    /// The list refers to a file that it does not have.
    #[error("the list of changes has no file {0}")]
    MissingFile(usize),
    /// The description of the changes could not be encoded or decoded.
    #[error("the changes cannot be described: {0}")]
    Manifest(#[from] serde_json::Error),
}
