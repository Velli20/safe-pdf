//! Failures of the command-line tool.

use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::invocation::USAGE;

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
    #[error("page {} does not exist; the document has {count} pages", .index.saturating_add(1))]
    NoSuchPage {
        /// The zero-based index asked for.
        index: usize,
        count: usize,
    },
    #[error("{0:?} was not found, so nothing was written")]
    TextNotFound(String),
    #[error("object {0} is not visible, so it cannot be scaled")]
    InvisibleObject(usize),
}

/// Reads the file at `path`.
pub(crate) fn read_file(path: &Path) -> Result<Vec<u8>, CliError> {
    std::fs::read(path).map_err(|source| CliError::Io {
        path: path.to_path_buf(),
        source,
    })
}

/// Writes `content` to the file at `path`.
pub(crate) fn write_file(path: &Path, content: &[u8]) -> Result<(), CliError> {
    std::fs::write(path, content).map_err(|source| CliError::Io {
        path: path.to_path_buf(),
        source,
    })
}
