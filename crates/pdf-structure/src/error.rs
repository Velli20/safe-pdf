//! Errors of the logical structure.

use thiserror::Error;

use crate::structure_tree::StructureElementId;

/// A result returned by operations on the logical structure.
pub type StructureResult<T> = Result<T, StructureError>;

/// Errors of the logical structure.
#[derive(Debug, Error)]
pub enum StructureError {
    /// A structure element is not in the tree.
    #[error("{0:?} is not in the structure tree")]
    UnknownElement(StructureElementId),
    /// Heading levels start at 1.
    #[error("a heading cannot have level 0")]
    InvalidHeadingLevel,
}
