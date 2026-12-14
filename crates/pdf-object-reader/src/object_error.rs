use thiserror::Error;

use crate::object_kind::ObjectKind;

/// Represents an error that can occur while handling objects.
#[derive(Debug, Error, Clone, PartialEq)]
pub enum ObjectError {
    /// Indicates that an attempt was made to insert an object into an `ObjectCollection`
    /// with an object number that already exists in the collection.
    #[error("Object with the given key {0} already exists in collection")]
    DuplicateKeyInObjectCollection(u32),
    /// Indicates that a parsed value is of a different kind than its position requires.
    #[error("Type mismatch: expected {expected:?}, but found {actual:?}")]
    TypeMismatch {
        /// The kind the position requires.
        expected: ObjectKind,
        /// The kind found.
        actual: ObjectKind,
    },
    #[error("Failed to convert number to the requested type")]
    NumberConversionError,
    #[error("Failed to resolve an object reference {obj_num}")]
    FailedResolveObjectReference { obj_num: u32 },
    #[error("Invalid array length: expected {expected}, but found {found}")]
    InvalidArrayLength { expected: usize, found: usize },
    /// Indicates a number that does not name any value of an enumerated parameter.
    #[error("Invalid value {found}; expected {expected}")]
    InvalidEnumValue { expected: &'static str, found: i32 },
    /// Indicates that a required key was not found in a dictionary
    #[error("Required key '{key}' not found in dictionary")]
    MissingRequiredKey { key: String },
    #[error("Unsupported stream filter: {0}")]
    UnsupportedFilter(String),
    #[error("Error while decoding stream: {0}")]
    DecompressionError(String),
}
