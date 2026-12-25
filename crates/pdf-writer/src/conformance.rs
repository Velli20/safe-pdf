//! Archival and accessibility standards.

use std::fmt;

use pdf_object_reader::object_id::ObjectId;

use crate::{
    document_assets::DocumentAssets, metadata::DocumentMetadata, object_ref::ObjectRef,
    output_intent::OutputIntent, save_options::SaveOptions,
};

/// A standard a document can be saved as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Conformance {
    /// PDF/A-2b: preserves the visual appearance.
    PdfA2b,
    /// PDF/A-2u: also makes all text extractable.
    PdfA2u,
    /// PDF/A-4: archival based on PDF 2.0.
    PdfA4,
    /// PDF/UA-1: accessibility based on PDF 1.7.
    PdfUa1,
    /// PDF/UA-2: accessibility based on PDF 2.0.
    PdfUa2,
}

/// A way a document breaks a standard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConformanceIssue {
    /// The standard.
    pub conformance: Conformance,
    /// What is missing or not allowed.
    pub violation: ConformanceViolation,
    /// The object at fault, unless it is the document as a whole.
    pub object: Option<ObjectId>,
}

/// Something a standard forbids or requires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConformanceViolation {
    /// The file is encrypted.
    Encrypted,
    /// The declared PDF version is not the one the standard is based on.
    WrongVersion,
    /// Device colors are used without an output intent.
    MissingOutputIntent,
    /// The document has no title.
    MissingTitle,
    /// The document has no language.
    MissingLanguage,
    /// Content is neither tagged nor marked as an artifact.
    UntaggedContent,
    /// A figure has no alternative text.
    MissingAlternativeText,
    /// Heading levels are skipped.
    SkippedHeadingLevel,
    /// A glyph has no Unicode text.
    UnmappedGlyph,
    /// An annotation has no appearance.
    MissingAppearance,
    /// An action the standard forbids.
    ForbiddenAction,
}

impl fmt::Display for ConformanceViolation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Encrypted => "encryption is not allowed",
            Self::WrongVersion => "the PDF version does not match the standard",
            Self::MissingOutputIntent => "device colors need an output intent",
            Self::MissingTitle => "a title is required",
            Self::MissingLanguage => "a language is required",
            Self::UntaggedContent => "content must be tagged or marked as an artifact",
            Self::MissingAlternativeText => "figures need alternative text",
            Self::SkippedHeadingLevel => "heading levels must not be skipped",
            Self::UnmappedGlyph => "every glyph needs Unicode text",
            Self::MissingAppearance => "annotations need an appearance",
            Self::ForbiddenAction => "the action is not allowed",
        })
    }
}

/// The parts of a document that decide whether it meets a standard.
#[expect(dead_code, reason = "not implemented yet")]
pub struct ConformanceSubject<'a> {
    /// The objects, fonts and structure.
    pub assets: &'a DocumentAssets,
    /// What the document says about itself.
    pub metadata: &'a DocumentMetadata,
    /// The declared output conditions.
    pub output_intents: &'a [ObjectRef<OutputIntent>],
    /// How the document is to be saved.
    pub options: &'a SaveOptions,
}

impl ConformanceSubject<'_> {
    /// Lists every way the document breaks the standards its options name.
    #[must_use]
    pub fn issues(&self) -> Vec<ConformanceIssue> {
        todo!("check each requested standard")
    }
}
