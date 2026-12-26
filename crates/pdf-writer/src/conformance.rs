//! Archival and accessibility standards.

use std::fmt;

use pdf_object_reader::object_id::ObjectId;

use crate::save_options::PdfVersion;

/// A standard a document can be saved as.
///
/// A document is only saved as one if it passes the checks a program can make. What needs
/// judgment is up to the author: whether the reading order makes sense, for example, or
/// whether an alternative text describes its figure.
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

impl Conformance {
    /// Whether the standard is about preserving documents.
    pub(crate) fn is_archival(self) -> bool {
        matches!(self, Self::PdfA2b | Self::PdfA2u | Self::PdfA4)
    }

    /// Whether the standard is about accessibility.
    pub(crate) fn is_accessible(self) -> bool {
        matches!(self, Self::PdfUa1 | Self::PdfUa2)
    }

    /// Whether the standard is part 2 of PDF/A.
    pub(crate) fn is_pdf_a2(self) -> bool {
        matches!(self, Self::PdfA2b | Self::PdfA2u)
    }

    /// The version of PDF the standard is based on.
    pub(crate) fn version(self) -> PdfVersion {
        match self {
            Self::PdfA2b | Self::PdfA2u | Self::PdfUa1 => PdfVersion::V1_7,
            Self::PdfA4 | Self::PdfUa2 => PdfVersion::V2_0,
        }
    }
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
    /// Device colors or transparency are used without an output intent.
    MissingOutputIntent,
    /// Device colors are used that the output intent is not for, or there is more than one
    /// output profile.
    UnsuitableOutputIntent,
    /// An ICC profile is of a kind or version that is not allowed, or a CMYK profile is both
    /// that of a color and that of the output intent.
    UnsuitableProfile,
    /// The document has no title.
    MissingTitle,
    /// The document has no language.
    MissingLanguage,
    /// A language is not a valid tag, such as `en-US`.
    InvalidLanguage,
    /// Content is neither tagged nor marked as an artifact.
    UntaggedContent,
    /// Tagged content and an artifact contain each other.
    MisnestedArtifact,
    /// A figure, formula, annotation or form field has no alternative text or description.
    MissingAlternativeText,
    /// Heading levels are skipped.
    SkippedHeadingLevel,
    /// A structure element is in one it cannot belong to, such as a list item outside a list.
    MisplacedElement,
    /// The rows of a table cover different numbers of columns.
    IrregularTable,
    /// A list has labels but does not state their numbering.
    MissingListNumbering,
    /// A type of the document's own has the name of a standard one.
    RemappedStandardType,
    /// A glyph has no Unicode text.
    UnmappedGlyph,
    /// Text contains a character its font has no glyph for.
    MissingGlyph,
    /// An annotation has no appearance.
    MissingAppearance,
    /// An annotation of a kind that is not allowed, which push buttons are in PDF/A.
    ForbiddenAnnotation,
    /// An annotation is hidden or not printed.
    ForbiddenAnnotationFlags,
    /// An annotation is not in a structure element for its kind: a link in a link, a form
    /// field alone in a form element, any other in an annotation element.
    MisplacedAnnotation,
    /// An action the standard forbids.
    ForbiddenAction,
    /// A link or bookmark leads to a page instead of a structure element.
    PageDestination,
    /// A file is attached. Whether it conforms to PDF/A itself, as it has to, is not checked.
    ForbiddenAttachment,
    /// An image is smoothed when it is enlarged.
    InterpolatedImage,
    /// An image is in the JPEG 2000 format, whose use in PDF/A is restricted in ways that are
    /// not checked.
    UnverifiedImage,
    /// A layer is printed when it is not shown, or the other way around.
    LayerPrintState,
    /// A number, name, string, page or nesting is larger than allowed.
    LimitExceeded,
}

impl fmt::Display for ConformanceViolation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Encrypted => "encryption is not allowed",
            Self::WrongVersion => "the PDF version does not match the standard",
            Self::MissingOutputIntent => "device colors and transparency need an output intent",
            Self::UnsuitableOutputIntent => "the output intent is not for the colors used",
            Self::UnsuitableProfile => "the ICC profile is not allowed",
            Self::MissingTitle => "a title is required",
            Self::MissingLanguage => "a language is required",
            Self::InvalidLanguage => "a language is not a valid tag",
            Self::UntaggedContent => "content must be tagged or marked as an artifact",
            Self::MisnestedArtifact => "tagged content and artifacts must not contain each other",
            Self::MissingAlternativeText => {
                "figures, formulas, annotations and form fields need alternative text"
            }
            Self::SkippedHeadingLevel => "heading levels must not be skipped",
            Self::MisplacedElement => "a structure element is in one it cannot belong to",
            Self::IrregularTable => "the rows of a table must cover the same number of columns",
            Self::MissingListNumbering => "a list with labels must state their numbering",
            Self::RemappedStandardType => "standard structure types must not be mapped to others",
            Self::UnmappedGlyph => "every glyph needs Unicode text",
            Self::MissingGlyph => "the font has no glyph for a character",
            Self::MissingAppearance => "annotations need an appearance",
            Self::ForbiddenAnnotation => "the kind of annotation is not allowed",
            Self::ForbiddenAnnotationFlags => "annotations must be shown and printed",
            Self::MisplacedAnnotation => "an annotation is not in a structure element for its kind",
            Self::ForbiddenAction => "the action is not allowed",
            Self::PageDestination => "destinations must be structure elements",
            Self::ForbiddenAttachment => "attached files cannot be verified",
            Self::InterpolatedImage => "images must not be interpolated",
            Self::UnverifiedImage => "JPEG 2000 images cannot be verified",
            Self::LayerPrintState => "layers must be printed as they are shown",
            Self::LimitExceeded => "a size limit is exceeded",
        })
    }
}

/// The ways a document breaks one standard.
pub(crate) struct ConformanceReport {
    /// The standard.
    pub(crate) conformance: Conformance,
    /// What was found so far.
    pub(crate) issues: Vec<ConformanceIssue>,
}

impl ConformanceReport {
    /// Creates a report without issues.
    pub(crate) fn new(conformance: Conformance) -> Self {
        Self {
            conformance,
            issues: Vec::new(),
        }
    }

    /// Adds `violation` by `object`, once.
    pub(crate) fn add(&mut self, violation: ConformanceViolation, object: Option<ObjectId>) {
        let issue = ConformanceIssue {
            conformance: self.conformance,
            violation,
            object,
        };
        if !self.issues.contains(&issue) {
            self.issues.push(issue);
        }
    }

    /// Adds `violation` by `object` unless `is_met`.
    pub(crate) fn require(
        &mut self,
        is_met: bool,
        violation: ConformanceViolation,
        object: Option<ObjectId>,
    ) {
        if !is_met {
            self.add(violation, object);
        }
    }
}
