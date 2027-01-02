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
    /// A place is past the end of the content of its element.
    #[error("the structure tree has no such place")]
    UnknownPlace,
    /// An element was to be moved into itself.
    #[error("{0:?} cannot be in itself")]
    NestedInItself(StructureElementId),
    /// Content was to be at the top level, where only elements can be.
    #[error("only structure elements can be at the top level")]
    ContentOutsideElements,
}
