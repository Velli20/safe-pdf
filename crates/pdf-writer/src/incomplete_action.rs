//! The error of actions and destinations that cannot be written.

use thiserror::Error;

use crate::object_write_error::ObjectWriteError;

/// An action or destination lacks what a viewer needs to follow it, which happens when it was
/// read from a document and is of a kind that is not retained in full.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("{0} cannot be written")]
pub struct IncompleteActionError(pub(crate) &'static str);

impl From<IncompleteActionError> for ObjectWriteError {
    fn from(error: IncompleteActionError) -> Self {
        Self::Encode(Box::new(error))
    }
}
