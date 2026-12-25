//! Descriptive metadata.

use crate::pdf_date::PdfDate;

/// What a document says about itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocumentMetadata {
    /// The title. PDF/UA requires one.
    pub title: Option<String>,
    /// The authors.
    pub authors: Vec<String>,
    /// The subject.
    pub subject: Option<String>,
    /// The keywords.
    pub keywords: Vec<String>,
    /// The application the content was made with.
    pub creator: Option<String>,
    /// The natural language, such as `en-US`. PDF/UA requires one.
    pub language: Option<String>,
    /// When the document was created.
    pub created: Option<PdfDate>,
    /// When the document was last changed.
    pub modified: Option<PdfDate>,
}
