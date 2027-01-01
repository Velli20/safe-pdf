//! Archival and accessibility standards.

use pdf_annotation_core::metadata::AnnotationFlags;
use pdf_object_reader::object_id::ObjectId;
use pdf_object_writer::PdfVersion;
use thiserror::Error;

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
    #[must_use]
    pub fn is_accessible(self) -> bool {
        matches!(self, Self::PdfUa1 | Self::PdfUa2)
    }

    /// Whether the standard is part 2 of PDF/A.
    #[must_use]
    pub fn is_pdf_a2(self) -> bool {
        matches!(self, Self::PdfA2b | Self::PdfA2u)
    }

    /// The flags that keep an annotation from being shown and that the standard forbids.
    pub(crate) fn concealing_flags(self) -> AnnotationFlags {
        match self {
            Self::PdfA2b | Self::PdfA2u | Self::PdfA4 => {
                AnnotationFlags::INVISIBLE
                    | AnnotationFlags::HIDDEN
                    | AnnotationFlags::NO_VIEW
                    | AnnotationFlags::TOGGLE_NO_VIEW
            }
            Self::PdfUa1 => AnnotationFlags::empty(),
            Self::PdfUa2 => AnnotationFlags::INVISIBLE | AnnotationFlags::NO_VIEW,
        }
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
    /// An array that defines a color space is malformed, so the space cannot be checked.
    #[error("a color space is malformed")]
    MalformedColorSpace,
    /// The metadata of the document does not say that it meets the standard.
    #[error("the metadata does not declare the standard")]
    MissingIdentification,
    /// The document does not declare that its tags can be relied on.
    #[error("the document is not declared to be tagged")]
    NotDeclaredTagged,
    /// The document declares that its tags may be wrong.
    #[error("the document declares that its tags may be wrong")]
    SuspectTags,
    /// Viewers show the name of the file instead of the title.
    #[error("viewers must be told to show the title")]
    HiddenTitle,
    /// The tab key does not go through the annotations of a page in the order of the tags.
    #[error("the tab order of a page with annotations must follow the tags")]
    WrongTabOrder,
    /// A type of structure element is neither standard nor mapped to a standard one.
    #[error("a structure type is not mapped to a standard one")]
    UnmappedType,
    /// The header cells of a table do not say which cells they describe.
    #[error("the header cells of a table need a scope")]
    MissingHeaderScope,
    /// The font of visible text is not in the document.
    #[error("fonts must be embedded")]
    UnembeddedFont,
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
    /// An entry of an annotation is missing or malformed, so the annotation cannot be checked.
    #[error("an annotation is malformed")]
    MalformedAnnotation,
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
