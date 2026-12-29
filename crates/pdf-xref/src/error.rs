use std::{io, num::TryFromIntError};

use pdf_object_reader::ObjectReadError;
use pdf_object_writer::ObjectWriteError;
use pdf_parser::error::ParserError;
use thiserror::Error;

/// An error that prevents a usable cross-reference table from being built.
#[derive(Debug, Error)]
pub enum XrefError {
    /// The input's syntax could not be parsed.
    #[error(transparent)]
    Parser(#[from] ParserError),
    /// A value read before the table exists could not be decoded.
    #[error("object read error: {0}")]
    Read(#[from] ObjectReadError),
    /// No `startxref` marker leads to a table, and reconstruction found no rooted trailer.
    #[error("missing startxref marker in PDF")]
    MissingStartXref,
    /// No cross-reference section can be read at the declared offset.
    #[error("invalid cross-reference table at offset {offset}")]
    InvalidXrefAtOffset { offset: usize },
    /// The status letter of a table row is none of `n`, `f` and `o`.
    #[error("invalid status '{0}' in a cross-reference table row")]
    InvalidEntryStatus(char),
    /// A table row ends without a status letter.
    #[error("missing status in a cross-reference table row")]
    MissingEntryStatus,
}

/// An error that prevents a cross-reference section from being written.
#[derive(Debug, Error)]
pub enum XrefWriteError {
    /// The trailer could not be written.
    #[error(transparent)]
    Object(#[from] ObjectWriteError),
    /// The output could not be written.
    #[error("failed to write the cross-reference section: {0}")]
    Io(#[from] io::Error),
    /// A cross-reference table cannot locate objects packed into object streams.
    #[error("a cross-reference table cannot locate an object packed into object stream {0}")]
    PackedObjectInTable(u32),
    /// An offset or count does not fit in the section.
    #[error("the file is too large")]
    FileTooLarge,
}

/// Only for offsets and counts in the section.
impl From<TryFromIntError> for XrefWriteError {
    fn from(_: TryFromIntError) -> Self {
        Self::FileTooLarge
    }
}
