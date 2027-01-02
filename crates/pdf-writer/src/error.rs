//! Errors raised while building or saving a document.

use std::{io, num::TryFromIntError};

use pdf_annotation_core::{
    AnnotationLayerError, error::ValidationError, fields::FieldId, models::AnnotationId,
};
use pdf_content_stream::error::ContentEncodeError;
use pdf_document_edit::error::DocumentEditError;
use pdf_encryption::EncryptionError;
use pdf_filter::error::FilterError;
use pdf_font::FontError;
use pdf_font_embedding::FontEmbeddingError;
use pdf_graphics::dash_pattern::DashPatternError;
use pdf_image::ImageFileError;
use pdf_object_reader::{BoxedError, ObjectReadError, object_id::ObjectId, pdf_name::PdfName};
use pdf_object_writer::ObjectWriteError;
use pdf_page_content::PageObjectId;
use pdf_standards::ConformanceIssue;
use pdf_structure::{StructureElementId, StructureError};
use pdf_text_engine::TextError;
use pdf_xref::error::XrefWriteError;
use thiserror::Error;

use crate::redaction_report::RedactionProblem;

/// A result returned by PDF writing operations.
pub type WriteResult<T> = Result<T, WriteError>;

/// Errors raised while building or saving a document.
#[derive(Debug, Error)]
pub enum WriteError {
    /// The output could not be written.
    #[error("failed to write the document: {0}")]
    Io(#[from] io::Error),
    /// A value could not be encoded as an object.
    #[error(transparent)]
    Object(#[from] ObjectWriteError),
    /// An object of the document being edited could not be read.
    #[error(transparent)]
    ObjectRead(#[from] ObjectReadError),
    /// A font could not be embedded, or text not be shaped with it.
    #[error(transparent)]
    FontEmbedding(#[from] FontEmbeddingError),
    /// Stream data could not be encoded.
    #[error(transparent)]
    Filter(#[from] FilterError),
    /// An image could not be embedded.
    #[error(transparent)]
    Image(#[from] ImageFileError),
    /// A gradient cannot be written as a shading.
    #[error("invalid gradient: {0}")]
    InvalidGradient(&'static str),
    /// An object could not be encrypted.
    #[error(transparent)]
    Encryption(#[from] EncryptionError),
    /// The host's signer failed.
    #[error("signing failed: {0}")]
    Signing(#[source] BoxedError),
    /// The signer returned more bytes than it reserved.
    #[error("signature is {actual} bytes long but only {reserved} were reserved")]
    SignatureTooLong {
        /// Bytes reserved in the file.
        reserved: usize,
        /// Bytes the signer returned.
        actual: usize,
    },
    /// The field to sign holds a signature.
    #[error("the field {0:?} is already signed")]
    FieldAlreadySigned(String),
    /// A certifying signature was to be added to a document that is signed already.
    #[error("a certifying signature must be the first one of the document")]
    CertificationNotFirst,
    /// The document breaks a standard it was to be saved as; nothing was written.
    #[error("the document breaks {} conformance requirements", .0.len())]
    Conformance(Vec<ConformanceIssue>),
    /// Something that was to be removed for good could not be, or may still be in the file; nothing
    /// was written.
    #[error("the document cannot be redacted: {}", listed(.0))]
    Redaction(Vec<RedactionProblem>),
    /// An existing document was to be saved as a standard, which its original content may break.
    #[error("conformance of an existing document cannot be verified")]
    UnverifiableConformance,
    /// An annotation or field breaks the rules of the annotation model.
    #[error(transparent)]
    InvalidAnnotation(#[from] ValidationError),
    /// An annotation's border has dashes that cannot be drawn.
    #[error("invalid dashes: {0}")]
    InvalidDashes(#[from] DashPatternError),
    /// An annotation or its field shows text, but no font was given to draw it with.
    #[error("the annotation shows text but has no font to draw it with")]
    MissingAnnotationFont,
    /// A popup belongs to no annotation of its page, or to another popup.
    #[error("{0:?} cannot have a popup on this page")]
    InvalidPopupParent(AnnotationId),
    /// A widget displays a field the form does not have.
    #[error("the form has no field {0:?}")]
    UnknownField(FieldId),
    /// A field has no name, or a part of it between periods is empty.
    #[error("invalid field name {0:?}")]
    InvalidFieldName(String),
    /// Two fields have the same name, or one is named like a group of others.
    #[error("the field name {0:?} conflicts with that of another field")]
    FieldNameTaken(String),
    /// A field was to lose a value or limit that a group above it still states.
    #[error("the field {0:?} would take a value or limit from its group")]
    InheritedFieldEntry(String),
    /// A place was to be given a name that links to another place of the document use.
    #[error("another destination has the name {0:?}")]
    DestinationNameTaken(String),
    /// The annotations of the document being edited could not be read.
    #[error(transparent)]
    AnnotationLayer(#[from] AnnotationLayerError),
    /// The annotations to apply were not read from the document being edited.
    #[error("the annotations belong to another document")]
    ForeignSnapshot,
    /// Annotations were applied before. Applying them again would add the new ones twice.
    #[error("annotations were already applied to this document")]
    AnnotationsAlreadyApplied,
    /// The page draws no such object.
    #[error("the page has no object {}", .0.0)]
    UnknownPageObject(PageObjectId),
    /// The page has no such text.
    #[error("the page has no such text")]
    UnknownText,
    /// An object is of a kind that cannot be changed this way.
    #[error("the object cannot be changed: {0}")]
    UneditableObject(&'static str),
    /// One use of a form XObject was to change, but the form has tags, which belong to the form
    /// that all uses share. All of them can be changed instead.
    #[error("one use of a tagged form cannot be changed apart from the others")]
    TaggedForm,
    /// An object was to be transformed by a matrix that cannot be inverted, or is drawn with one.
    #[error("the object cannot be transformed by a matrix without an inverse")]
    UnusableTransform,
    /// Content was to be added in an area that is empty or not finite.
    #[error("content cannot be added in an area that is empty or not finite")]
    InvalidPlacement,
    /// A page was to be straightened by an angle that is not finite or that [`QuarterTurn`]s are
    /// for.
    ///
    /// [`QuarterTurn`]: pdf_graphics::QuarterTurn
    #[error("a page cannot be straightened by {0} degrees")]
    InvalidSkew(f32),
    /// An image was to be cropped to an area that shows nothing of it.
    #[error("an image cannot be cropped to an area that is not finite or shows nothing of it")]
    InvalidCrop,
    /// Text was to be added in a size that is not positive.
    #[error("text cannot have the font size {0}")]
    InvalidFontSize(f32),
    /// The same text was replaced twice in one edit.
    #[error("two replacements overlap in the text")]
    OverlappingTextEdits,
    /// No available font has these characters of new text.
    #[error("no font can draw {0:?}")]
    UndrawableText(String),
    /// Text could not be decoded or laid out.
    #[error(transparent)]
    Text(#[from] TextError),
    /// A font could not be loaded.
    #[error(transparent)]
    Font(#[from] FontError),
    /// Content was tagged in a form, pattern or annotation appearance, which can be drawn more
    /// than once. Drawing the form can be tagged instead.
    #[error("only content drawn directly on a page can be tagged")]
    TaggedOutsidePage,
    /// Content that cannot be divided does not fit on an empty page.
    #[error("content does not fit on a page: {0}")]
    ContentTooLarge(&'static str),
    /// The cells of a table do not form a grid, or hold something they cannot.
    #[error("invalid table: {0}")]
    InvalidTable(&'static str),
    /// A page header or footer contains a page break.
    #[error("a page header or footer contains a page break")]
    PageBreakInBand,
    /// A structure element is not one of this document.
    #[error("{0:?} is not in the structure tree of this document")]
    UnknownStructureElement(StructureElementId),
    /// Something tagged is not a page or annotation of this document.
    #[error("object {0:?} is tagged but is not a page or annotation of this document")]
    UnknownTaggedObject(ObjectId),
    /// Content was to be tagged that belongs to a structure element or is an artifact already.
    #[error("object {} of the page is tagged or an artifact already", .0.0)]
    ContentAlreadyMarked(PageObjectId),
    /// An annotation was to be tagged that belongs to a structure element already.
    #[error("the annotation {0:?} is tagged already")]
    AnnotationAlreadyTagged(ObjectId),
    /// A structure element was to be moved to a place where it cannot be.
    #[error(transparent)]
    InvalidStructureEdit(StructureError),
    /// The standard that a document was to be declared to meet is not about accessibility.
    #[error("the standard is not about accessibility")]
    NotAnAccessibilityStandard,
    /// Heading levels start at 1.
    #[error("a heading cannot have level 0")]
    InvalidHeadingLevel,
    /// Two structure types have the same name but stand for different standard ones.
    #[error("the structure type {0:?} is already mapped to another one")]
    RoleMappedTwice(PdfName),
    /// The page index is past the end of the document.
    #[error("the document has no page at index {0}")]
    PageOutOfRange(usize),
    /// The same page was to be copied twice at once, so that links to it would be ambiguous.
    #[error("the page at index {0} is listed twice")]
    PageCopiedTwice(usize),
    /// All pages were to be removed, but a document needs one.
    #[error("no pages were chosen to keep")]
    NoPagesKept,
    /// A page was to be cropped to an area that is empty, not finite or outside its medium.
    #[error("the page cannot be cropped to an area that shows nothing of it")]
    InvalidCropBox,
    /// The soft mask mode was not recognized when it was read.
    #[error("unknown soft mask mode")]
    UnsupportedMaskMode,
    /// The operators of a content stream could not be written.
    #[error(transparent)]
    Content(#[from] ContentEncodeError),
    /// The cross-reference section could not be written.
    #[error(transparent)]
    CrossReference(#[from] XrefWriteError),
    /// A length or offset does not fit in the file format.
    #[error("the file is too large")]
    FileTooLarge,
    /// A cross-reference section of the edited file was not usable where the file declares
    /// it, so an incremental update has none to follow. The document can still be rewritten.
    #[error("the source file is damaged and cannot be updated incrementally")]
    NoCrossReferenceSection,
}

/// The descriptions of `problems`, one after another.
fn listed(problems: &[RedactionProblem]) -> String {
    let problems: Vec<_> = problems.iter().map(ToString::to_string).collect();
    problems.join("; ")
}

impl From<StructureError> for WriteError {
    fn from(error: StructureError) -> Self {
        match error {
            StructureError::UnknownElement(element) => Self::UnknownStructureElement(element),
            StructureError::InvalidHeadingLevel => Self::InvalidHeadingLevel,
            StructureError::UnknownPlace
            | StructureError::NestedInItself(_)
            | StructureError::ContentOutsideElements => Self::InvalidStructureEdit(error),
        }
    }
}

impl From<DocumentEditError> for WriteError {
    fn from(error: DocumentEditError) -> Self {
        match error {
            DocumentEditError::ObjectWrite(error) => Self::Object(error),
            DocumentEditError::ObjectRead(error) => Self::ObjectRead(error),
            DocumentEditError::DestinationNameTaken(name) => Self::DestinationNameTaken(name),
            DocumentEditError::FieldNameTaken(name) => Self::FieldNameTaken(name),
            DocumentEditError::InheritedFieldEntry(name) => Self::InheritedFieldEntry(name),
            DocumentEditError::TooManyPages => Self::FileTooLarge,
        }
    }
}

/// Only for lengths, counts and offsets in the file. Other conversions, such as those of numbers
/// read from a font, need an error of their own.
impl From<TryFromIntError> for WriteError {
    fn from(_: TryFromIntError) -> Self {
        Self::FileTooLarge
    }
}

/// Lets the encoding of a value use operations that fail for other reasons.
impl From<WriteError> for ObjectWriteError {
    fn from(error: WriteError) -> Self {
        match error {
            WriteError::Object(error) => error,
            error => Self::Encode(Box::new(error)),
        }
    }
}
