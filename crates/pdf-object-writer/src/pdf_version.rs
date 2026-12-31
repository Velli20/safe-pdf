//! Versions of PDF that are written.

/// The PDF version a file declares.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum PdfVersion {
    /// PDF 1.7 (ISO 32000-1).
    V1_7,
    /// PDF 2.0 (ISO 32000-2).
    #[default]
    V2_0,
}
