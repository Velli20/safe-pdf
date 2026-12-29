//! Errors raised while encoding objects.

use std::{io, num::TryFromIntError};

use pdf_graphics::BlendMode;
use pdf_object_reader::{BoxedError, object_id::ObjectId, object_kind::ObjectKind};
use thiserror::Error;

/// A result returned by the encoding of objects.
pub type ObjectWriteResult<T> = Result<T, ObjectWriteError>;

/// Errors raised while encoding objects.
#[derive(Debug, Error)]
pub enum ObjectWriteError {
    /// Every object number is taken.
    #[error("the document has too many objects")]
    TooManyObjects,
    /// A reserved object was never given a value.
    #[error("object {0:?} was reserved but never filled")]
    UnfilledObject(ObjectId),
    /// An entry was to be added to an object that is not a dictionary of this document.
    #[error("object {0:?} is not a dictionary of this document")]
    NotADictionary(ObjectId),
    /// PDF has no syntax for infinities and NaN.
    #[error("a number is not finite")]
    NonFiniteNumber,
    /// A value of the parser that describes file structure was used as an object.
    #[error("{0:?} is file structure, not an object")]
    NotAnObject(ObjectKind),
    /// The output could not be written.
    #[error("failed to write an object: {0}")]
    Io(#[from] io::Error),
    /// The blend mode exists only inside the renderer.
    #[error("PDF has no blend mode {0:?}")]
    UnsupportedBlendMode(BlendMode),
    /// A length or count does not fit in the file format.
    #[error("the file is too large")]
    ValueTooLarge,
    /// A value has no PDF representation, for a reason only its own type knows.
    #[error(transparent)]
    Encode(BoxedError),
}

/// Only for lengths and counts in the file. Other conversions need an error of their own.
impl From<TryFromIntError> for ObjectWriteError {
    fn from(_: TryFromIntError) -> Self {
        Self::ValueTooLarge
    }
}
