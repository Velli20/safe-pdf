//! Archival and accessibility standards.

use pdf_object_reader::object_id::ObjectId;
use thiserror::Error;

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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ConformanceViolation {
    /// The file is encrypted.
    #[error("encryption is not allowed")]
    Encrypted,
    /// The declared PDF version is not the one the standard is based on.
    #[error("the PDF version does not match the standard")]
    WrongVersion,
    /// Device colors or transparency are used without an output intent.
    #[error("device colors and transparency need an output intent")]
    MissingOutputIntent,
    /// Device colors are used that the output intent is not for, or there is more than one
    /// output profile.
    #[error("the output intent is not for the colors used")]
    UnsuitableOutputIntent,
    /// An ICC profile is of a kind or version that is not allowed, or a CMYK profile is both
    /// that of a color and that of the output intent.
    #[error("the ICC profile is not allowed")]
    UnsuitableProfile,
    /// The document has no title.
    #[error("a title is required")]
    MissingTitle,
    /// The document has no language.
    #[error("a language is required")]
    MissingLanguage,
    /// A language is not a valid tag, such as `en-US`.
    #[error("a language is not a valid tag")]
    InvalidLanguage,
    /// Content is neither tagged nor marked as an artifact.
    #[error("content must be tagged or marked as an artifact")]
    UntaggedContent,
    /// Tagged content and an artifact contain each other.
    #[error("tagged content and artifacts must not contain each other")]
    MisnestedArtifact,
    /// A figure, formula, annotation or form field has no alternative text or description.
    #[error("figures, formulas, annotations and form fields need alternative text")]
    MissingAlternativeText,
    /// Heading levels are skipped.
    #[error("heading levels must not be skipped")]
    SkippedHeadingLevel,
    /// A structure element is in one it cannot belong to, such as a list item outside a list.
    #[error("a structure element is in one it cannot belong to")]
    MisplacedElement,
    /// The rows of a table cover different numbers of columns.
    #[error("the rows of a table must cover the same number of columns")]
    IrregularTable,
    /// A list has labels but does not state their numbering.
    #[error("a list with labels must state their numbering")]
    MissingListNumbering,
    /// A type of the document's own has the name of a standard one.
    #[error("standard structure types must not be mapped to others")]
    RemappedStandardType,
    /// A glyph has no Unicode text.
    #[error("every glyph needs Unicode text")]
    UnmappedGlyph,
    /// Text contains a character its font has no glyph for.
    #[error("the font has no glyph for a character")]
    MissingGlyph,
    /// An annotation has no appearance.
    #[error("annotations need an appearance")]
    MissingAppearance,
    /// An annotation of a kind that is not allowed, which push buttons are in PDF/A.
    #[error("the kind of annotation is not allowed")]
    ForbiddenAnnotation,
    /// An annotation is hidden or not printed.
    #[error("annotations must be shown and printed")]
    ForbiddenAnnotationFlags,
    /// An annotation is not in a structure element for its kind: a link in a link, a form
    /// field alone in a form element, any other in an annotation element.
    #[error("an annotation is not in a structure element for its kind")]
    MisplacedAnnotation,
    /// An action the standard forbids.
    #[error("the action is not allowed")]
    ForbiddenAction,
    /// A link or bookmark leads to a page instead of a structure element.
    #[error("destinations must be structure elements")]
    PageDestination,
    /// A file is attached. Whether it conforms to PDF/A itself, as it has to, is not checked.
    #[error("attached files cannot be verified")]
    ForbiddenAttachment,
    /// An image is smoothed when it is enlarged.
    #[error("images must not be interpolated")]
    InterpolatedImage,
    /// An image is in the JPEG 2000 format, whose use in PDF/A is restricted in ways that are
    /// not checked.
    #[error("JPEG 2000 images cannot be verified")]
    UnverifiedImage,
    /// A layer is printed when it is not shown, or the other way around.
    #[error("layers must be printed as they are shown")]
    LayerPrintState,
    /// A number, name, string, page or nesting is larger than allowed.
    #[error("a size limit is exceeded")]
    LimitExceeded,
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

    /// Adds what `object` breaks.
    pub(crate) fn of(&mut self, object: ObjectId) -> ObjectReport<'_> {
        ObjectReport {
            report: self,
            object,
        }
    }

    /// Adds `violation` by the document as a whole unless `is_met`.
    pub(crate) fn require(&mut self, is_met: bool, violation: ConformanceViolation) {
        if !is_met {
            self.add(violation, None);
        }
    }

    /// Adds `violation` by `object`, or by the document as a whole, once.
    fn add(&mut self, violation: ConformanceViolation, object: Option<ObjectId>) {
        let issue = ConformanceIssue {
            conformance: self.conformance,
            violation,
            object,
        };
        if !self.issues.contains(&issue) {
            self.issues.push(issue);
        }
    }
}

/// The ways one object breaks a standard.
pub(crate) struct ObjectReport<'a> {
    /// What the whole document breaks.
    report: &'a mut ConformanceReport,
    /// The object at fault.
    pub(crate) object: ObjectId,
}

impl ObjectReport<'_> {
    /// The standard.
    pub(crate) fn conformance(&self) -> Conformance {
        self.report.conformance
    }

    /// Adds `violation`.
    pub(crate) fn add(&mut self, violation: ConformanceViolation) {
        self.report.add(violation, Some(self.object));
    }

    /// Adds `violation` unless `is_met`.
    pub(crate) fn require(&mut self, is_met: bool, violation: ConformanceViolation) {
        if !is_met {
            self.add(violation);
        }
    }
}
