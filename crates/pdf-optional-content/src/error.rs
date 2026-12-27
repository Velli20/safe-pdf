//! Errors decoding optional content declarations.

/// A failure decoding an optional content declaration.
#[derive(Debug, thiserror::Error)]
pub enum OptionalContentError {
    /// An error returned while reading or resolving a PDF object.
    #[error("{0}")]
    Object(#[from] pdf_object_reader::object_error::ObjectError),
    /// An entry is present but has the wrong type or value shape.
    #[error("invalid optional content entry '/{entry:?}': {reason}")]
    InvalidEntry {
        /// The dictionary key of the offending entry.
        entry: &'static [u8],
        /// Why the entry was rejected.
        reason: String,
    },
    /// A required entry is missing.
    #[error("missing required optional content entry '/{entry:?}'")]
    MissingEntry {
        /// The dictionary key of the missing entry.
        entry: &'static [u8],
    },
    /// A group was read without its reference, so an action on it cannot be written.
    #[error("an action on an unidentified layer cannot be written")]
    UnidentifiedGroup,
}

impl From<OptionalContentError> for pdf_object_reader::ObjectReadError {
    fn from(source: OptionalContentError) -> Self {
        Self::Decode {
            target: "optional content",
            source: Box::new(source),
        }
    }
}

impl From<OptionalContentError> for pdf_object_writer::ObjectWriteError {
    fn from(source: OptionalContentError) -> Self {
        Self::Encode(Box::new(source))
    }
}
