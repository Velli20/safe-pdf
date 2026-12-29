//! Choices made when a document is saved as a complete file.

use pdf_encryption::EncryptionSettings;
use pdf_filter::encode::CompressionLevel;
use pdf_object_reader::object_variant::ObjectVariant;
use pdf_xref::trailer::Trailer;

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

/// The layout an update to the file that ends with the trailer has to use, which is told by the
/// kind of cross-reference section the trailer belongs to. Only the dictionary of a stream has
/// field widths; some writers leave its `/Type` in the trailer of a table.
impl From<&Trailer> for FileLayout {
    fn from(trailer: &Trailer) -> Self {
        match trailer.dictionary.get(b"W") {
            Some(ObjectVariant::Array(_)) => Self::Compact,
            _ => Self::Classic,
        }
    }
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
