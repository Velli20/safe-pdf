use pdf_encryption::DecryptionError;
use pdf_object_reader::{ObjectReadError, object_error::ObjectError};
use pdf_parser::{error::ParserError, header::HeaderError};
use pdf_resources::error::PdfPagesError;
use pdf_utils::{ErrorTrace, TracedError};
use pdf_xref::error::XrefError;
use thiserror::Error;

/// Errors that can occur while reading a PDF document.
#[derive(Debug, Error)]
pub enum PdfReaderError {
    /// A failure while decoding the document's typed object graph.
    #[error(transparent)]
    ObjectRead(TracedError<pdf_object_reader::ObjectReadError>),
    #[error("missing trailer")]
    MissingTrailer,
    #[error("unexpected reference object at offset {offset}")]
    UnexpectedReference { offset: usize },
    #[error("{0}")]
    ObjectError(#[source] TracedError<ObjectError>),
    #[error("{0}")]
    PdfPagesError(#[source] TracedError<PdfPagesError>),
    #[error("{0}")]
    ParserError(#[source] TracedError<ParserError>),
    /// No usable cross-reference table could be built.
    #[error("{0}")]
    Xref(#[source] TracedError<XrefError>),
    #[error("Error parsing PDF header: {0}")]
    HeaderError(#[source] TracedError<HeaderError>),
    #[error("unsupported PDF version: {0}.{1}")]
    UnsupportedVersion(u8, u8),
    #[error("unsupported encryption version: {version}")]
    UnsupportedEncryptionVersion { version: i32 },
    #[error("incorrect password")]
    IncorrectPassword,
    #[error("unable to initialize document decryption: {0}")]
    DecryptionSetup(String),
    #[error("missing document ID required for encryption")]
    MissingDocumentId,
}

impl PdfReaderError {
    /// Returns the backtrace captured when a lower-level error entered the reader.
    pub fn trace(&self) -> Option<&ErrorTrace> {
        match self {
            Self::ObjectRead(error) => Some(error.trace()),
            Self::ObjectError(error) => Some(error.trace()),
            Self::PdfPagesError(error) => Some(error.trace()),
            Self::ParserError(error) => Some(error.trace()),
            Self::Xref(error) => Some(error.trace()),
            Self::HeaderError(error) => Some(error.trace()),
            _ => None,
        }
    }

    /// Converts a fatal encryption setup failure into the reader's public error model.
    pub(crate) fn from_decryption_setup(error: DecryptionError) -> Self {
        match error {
            DecryptionError::IncorrectPassword => Self::IncorrectPassword,
            DecryptionError::UnsupportedVersion { version } => {
                Self::UnsupportedEncryptionVersion { version }
            }
            error => Self::DecryptionSetup(error.to_string()),
        }
    }
}

impl From<pdf_object_reader::ObjectReadError> for PdfReaderError {
    /// Unwraps errors raised by this crate's own decoders and by the encryption dictionary's,
    /// so they keep their variant.
    #[track_caller]
    fn from(error: pdf_object_reader::ObjectReadError) -> Self {
        let error = match error {
            ObjectReadError::Decode { target, source } => {
                match source.downcast::<PdfReaderError>() {
                    Ok(error) => return *error,
                    Err(source) => match source.downcast::<DecryptionError>() {
                        Ok(error) => return Self::from_decryption_setup(*error),
                        Err(source) => ObjectReadError::Decode { target, source },
                    },
                }
            }
            error => error,
        };
        Self::ObjectRead(TracedError::new(error))
    }
}

impl From<PdfReaderError> for ObjectReadError {
    fn from(source: PdfReaderError) -> Self {
        Self::Decode {
            target: "PDF document",
            source: Box::new(source),
        }
    }
}

impl From<ObjectError> for PdfReaderError {
    #[track_caller]
    fn from(error: ObjectError) -> Self {
        Self::ObjectError(TracedError::new(error))
    }
}

impl From<PdfPagesError> for PdfReaderError {
    #[track_caller]
    fn from(error: PdfPagesError) -> Self {
        Self::PdfPagesError(TracedError::new(error))
    }
}

impl From<ParserError> for PdfReaderError {
    #[track_caller]
    fn from(error: ParserError) -> Self {
        Self::ParserError(TracedError::new(error))
    }
}

impl From<XrefError> for PdfReaderError {
    #[track_caller]
    fn from(error: XrefError) -> Self {
        Self::Xref(TracedError::new(error))
    }
}

impl From<HeaderError> for PdfReaderError {
    #[track_caller]
    fn from(error: HeaderError) -> Self {
        Self::HeaderError(TracedError::new(error))
    }
}
