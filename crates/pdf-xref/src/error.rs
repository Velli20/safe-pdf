use pdf_object_reader::ObjectReadError;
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
}
