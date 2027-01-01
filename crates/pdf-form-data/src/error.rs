//! Errors of reading and writing form data.

use pdf_object_reader::ObjectReadError;
use pdf_object_writer::ObjectWriteError;
use pdf_parser::error::ParserError;

/// The result of reading or writing form data.
pub type FormDataResult<T> = Result<T, FormDataError>;

/// Why form data cannot be read or written.
#[derive(Debug, thiserror::Error)]
pub enum FormDataError {
    /// The file is neither FDF nor XFDF.
    #[error("the file is neither FDF nor XFDF")]
    UnknownFormat,
    /// The file has more fields, longer texts or deeper groups than are read.
    #[error("the form data exceeds the limits for its size")]
    TooLarge,
    /// The file is encrypted.
    #[error("encrypted form data is not supported")]
    Encrypted,
    /// Something in an FDF file is not PDF syntax.
    #[error("the FDF file is damaged")]
    Syntax(#[from] ParserError),
    /// An object in an FDF file is missing or of another type.
    #[error("the FDF file has no readable form data")]
    Object(#[from] ObjectReadError),
    /// The values cannot be written as PDF objects.
    #[error("the form data cannot be written")]
    Write(#[from] ObjectWriteError),
    /// An XFDF file is not well-formed XML.
    #[error("the XFDF file is damaged: {0}")]
    Xml(&'static str),
    /// An XFDF file declares a document type, which could define entities.
    #[error("XFDF with a document type declaration is not supported")]
    DocumentType,
    /// An XFDF file is not in UTF-8.
    #[error("XFDF is only supported in UTF-8")]
    Encoding,
    /// A name or value has a control character, which XML cannot represent.
    #[error("the field {0:?} has a character that XFDF cannot represent")]
    UnrepresentableText(String),
}
