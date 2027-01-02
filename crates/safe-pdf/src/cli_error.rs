//! Failures of the command-line tool.

use std::path::{Path, PathBuf};

use safe_pdf::Document;
use thiserror::Error;

use crate::{invocation::USAGE, word_table::WordTableError};

/// Why the command failed.
#[derive(Debug, Error)]
pub(crate) enum CliError {
    #[error("{0}\n\n{USAGE}")]
    Usage(String),
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("cannot write output: {0}")]
    Output(#[from] std::io::Error),
    #[error(transparent)]
    Pdf(#[from] safe_pdf::Error),
    #[error(transparent)]
    FormData(#[from] safe_pdf::FormDataError),
    #[error("{path}: {source}")]
    Image {
        path: PathBuf,
        source: safe_pdf::Error,
    },
    #[error(transparent)]
    Export(#[from] safe_pdf::export::ExportError),
    #[error("page {} does not exist; the document has {count} pages", .index.saturating_add(1))]
    NoSuchPage {
        /// The zero-based index asked for.
        index: usize,
        count: usize,
    },
    #[error("{0:?} was not found, so nothing was written")]
    TextNotFound(String),
    #[error("{0:?} could not be replaced anywhere, so nothing was written")]
    TextNotReplaced(String),
    #[error("{0:?} could not be changed anywhere, so nothing was written")]
    TextNotChanged(String),
    #[error(
        "pages cannot be extracted from an encrypted file or with --incremental, since the other pages would stay in the file"
    )]
    IncrementalExtraction,
    #[error(transparent)]
    WordTable(#[from] WordTableError),
    #[error("the table has no words with an area, so nothing was written")]
    NoWords,
    #[error("the angle of the lines cannot be told; --degrees gives it")]
    UnknownSkew,
    #[error("the lines are straight, so nothing was written")]
    NotSkewed,
    #[error("no text to remove was found, so nothing was written")]
    NothingToRedact,
    #[error("no header, footer or watermark to remove was found, so nothing was written")]
    NoStamps,
    #[error("the file is encrypted, so the new one needs --output-password or --decrypt")]
    UnprotectedOutput,
    #[error("object {0} is not visible, so it cannot be scaled or turned")]
    InvisibleObject(usize),
}

/// Reads the file at `path`.
pub(crate) fn read_file(path: &Path) -> Result<Vec<u8>, CliError> {
    std::fs::read(path).map_err(|source| CliError::Io {
        path: path.to_path_buf(),
        source,
    })
}

/// The number of bytes in the file at `path`.
pub(crate) fn file_length(path: &Path) -> Result<u64, CliError> {
    let metadata = std::fs::metadata(path).map_err(|source| CliError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(metadata.len())
}

/// Opens the document in the file at `path`.
pub(crate) fn open_document(path: &Path, password: Option<&str>) -> Result<Document, CliError> {
    let bytes = read_file(path)?;
    let document = match password {
        Some(password) => Document::open_with_password(bytes, password.as_bytes())?,
        None => Document::open(bytes)?,
    };
    Ok(document)
}

/// Writes `content` to the file at `path`.
pub(crate) fn write_file(path: &Path, content: &[u8]) -> Result<(), CliError> {
    std::fs::write(path, content).map_err(|source| CliError::Io {
        path: path.to_path_buf(),
        source,
    })
}
