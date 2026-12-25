//! Errors raised while subsetting a font program.

use std::num::TryFromIntError;

use read_fonts::{ReadError, ps::error::Error as OutlineError, types::GlyphId};
use thiserror::Error;
use write_fonts::BuilderError;

/// Errors raised while subsetting a font program.
#[derive(Debug, Error)]
pub enum FontSubsetError {
    /// A table could not be read.
    #[error("malformed font table: {0}")]
    Table(#[from] ReadError),
    /// A part of a CFF program could not be read.
    #[error("malformed CFF program: {0}")]
    Outlines(#[from] OutlineError),
    /// A CFF dictionary ends within an entry.
    #[error("a CFF dictionary is truncated")]
    TruncatedDictionary,
    /// A CFF dictionary the program needs is not where it should be.
    #[error("a CFF dictionary is missing")]
    MissingDictionary,
    /// The program declares an outline outside its data.
    #[error("the outline of glyph {0} is out of bounds")]
    OutlineOutOfBounds(GlyphId),
    /// The new program could not be assembled.
    #[error("failed to assemble the font: {0}")]
    Assembly(#[from] BuilderError),
    /// A position or count of the program is negative or larger than its format allows.
    #[error("a number in the font program is out of range")]
    OutOfRange(#[from] TryFromIntError),
}
