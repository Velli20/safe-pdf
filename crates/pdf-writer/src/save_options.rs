//! Choices made when a document is saved as a complete file.

use pdf_encryption::EncryptionSettings;
use pdf_filter::encode::CompressionLevel;

use crate::conformance::Conformance;

/// The PDF version a file declares.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum PdfVersion {
    /// PDF 1.7 (ISO 32000-1).
    V1_7,
    /// PDF 2.0 (ISO 32000-2).
    #[default]
    V2_0,
}

/// How objects and cross-references are laid out in the file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FileLayout {
    /// Objects packed into compressed object streams, with a cross-reference stream.
    #[default]
    Compact,
    /// Every object on its own, with a plain-text cross-reference table.
    Classic,
}

/// Choices made when a document is saved as a complete file.
///
/// An incremental update takes none of these: it follows the file it extends.
#[derive(Clone, Default)]
pub struct SaveOptions {
    /// The declared version.
    pub version: PdfVersion,
    /// The arrangement of objects.
    pub layout: FileLayout,
    /// How hard streams are compressed.
    pub compression: CompressionLevel,
    /// Password protection, if any.
    pub encryption: Option<EncryptionSettings>,
    /// Standards the file must meet. They are checked before anything is written.
    pub conformance: Vec<Conformance>,
}
