//! Why an export fails.

use thiserror::Error;

/// Why a document could not be exported.
#[derive(Debug, Error)]
pub enum ExportError {
    /// The content could not be compressed.
    #[error("cannot compress the document: {0}")]
    Compression(#[from] std::io::Error),
    /// The file would be larger than its format allows, which is 4 GB or 65535 parts.
    #[error("the document is too large for a Word file")]
    TooLarge,
}
