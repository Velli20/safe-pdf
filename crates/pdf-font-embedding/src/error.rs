//! Errors raised while embedding fonts.

use std::io;

use pdf_font_subset::FontSubsetError;
use pdf_object_reader::{ObjectReadError, object_id::ObjectId};
use pdf_object_writer::ObjectWriteError;
use thiserror::Error;

/// A result returned by the embedding of fonts.
pub type FontEmbeddingResult<T> = Result<T, FontEmbeddingError>;

/// Errors raised while embedding fonts and shaping text with them.
#[derive(Debug, Error)]
pub enum FontEmbeddingError {
    /// A font program could not be loaded or measured.
    #[error("malformed font: {0}")]
    MalformedFont(String),
    /// A font program is of a kind that cannot be embedded.
    #[error("unsupported font: {0}")]
    UnsupportedFont(&'static str),
    /// The license bits of a font forbid embedding its outlines.
    #[error("the font's license does not allow embedding it")]
    EmbeddingForbidden,
    /// A font program could not be reduced to the glyphs used.
    #[error(transparent)]
    FontSubset(#[from] FontSubsetError),
    /// Positions in the text do not fit in memory.
    #[error("the text is too long to shape")]
    TextTooLong,
    /// Text that is not seen has more distinct characters than a font has codes.
    #[error("the invisible text has too many distinct characters for one font")]
    TooManyCodes,
    /// A reference names no font of this document.
    #[error("object {0:?} is not a font of this document")]
    UnknownFont(ObjectId),
    /// The map from glyphs to text could not be written.
    #[error("failed to write the character map: {0}")]
    CharacterMap(#[from] io::Error),
    /// A standard font could not be read back.
    #[error(transparent)]
    StandardFont(#[from] ObjectReadError),
    /// An object could not be encoded.
    #[error(transparent)]
    Object(#[from] ObjectWriteError),
}

impl From<FontEmbeddingError> for ObjectWriteError {
    fn from(error: FontEmbeddingError) -> Self {
        match error {
            FontEmbeddingError::Object(error) => error,
            error => Self::Encode(Box::new(error)),
        }
    }
}
