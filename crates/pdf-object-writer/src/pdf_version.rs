//! Versions of PDF that are written.

use std::fmt;

/// The PDF version a file declares.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum PdfVersion {
    /// PDF 1.7 (ISO 32000-1).
    V1_7,
    /// PDF 2.0 (ISO 32000-2).
    #[default]
    V2_0,
}

/// The version as the header of a file states it, such as `1.7`.
impl fmt::Display for PdfVersion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::V1_7 => "1.7",
            Self::V2_0 => "2.0",
        })
    }
}
