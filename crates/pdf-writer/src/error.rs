//! Errors raised while building or saving a document.

use std::{io, num::TryFromIntError};

use pdf_annotation_core::{
    AnnotationLayerError, error::ValidationError, fields::FieldId, models::AnnotationId,
};
use pdf_encryption::EncryptionError;
use pdf_filter::error::FilterError;
use pdf_font::FontError;
use pdf_font_subset::FontSubsetError;
use pdf_graphics::{BlendMode, ImageError, dash_pattern::DashPatternError};
use pdf_image::PdfImageError;
use pdf_object_reader::{
    BoxedError, ObjectReadError, object_id::ObjectId, object_kind::ObjectKind, pdf_name::PdfName,
};
use pdf_page_content::PageObjectId;
use pdf_text_engine::TextError;
use thiserror::Error;

use crate::{conformance::ConformanceIssue, structure_tree::StructureElementId};

/// A result returned by PDF writing operations.
pub type WriteResult<T> = Result<T, WriteError>;

/// Errors raised while building or saving a document.
#[derive(Debug, Error)]
pub enum WriteError {
    /// The output could not be written.
    #[error("failed to write the document: {0}")]
    Io(#[from] io::Error),
    /// An object of the document being edited could not be read.
    #[error(transparent)]
    ObjectRead(#[from] ObjectReadError),
    /// A font program could not be loaded or measured.
    #[error("malformed font: {0}")]
    MalformedFont(String),
    /// A font program is of a kind that cannot be embedded.
    #[error("unsupported font: {0}")]
    UnsupportedFont(&'static str),
    /// The license bits of a font forbid embedding its outlines.
    #[error("the font's license does not allow embedding it")]
    EmbeddingForbidden,
    /// A font program could not be reduced to the glyphs used.
    #[error(transparent)]
    FontSubset(#[from] FontSubsetError),
    /// Positions in the text do not fit in memory.
    #[error("the text is too long to shape")]
    TextTooLong,
    /// Stream data could not be encoded.
    #[error(transparent)]
    Filter(#[from] FilterError),
    /// Pixel data does not match its declared dimensions.
    #[error(transparent)]
    Image(#[from] ImageError),
    /// An image file is not of the format it was added as.
    #[error("malformed {format} image")]
    MalformedImage {
        /// The expected format.
        format: &'static str,
    },
    /// An ICC profile has no header, or is for a kind of color or device PDF cannot use it for.
    #[error("malformed or unsupported ICC profile")]
    MalformedProfile,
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
    /// An existing document was to be saved as a standard, which its original content may break.
    #[error("conformance of an existing document cannot be verified")]
    UnverifiableConformance,
    /// An action or destination lacks what a viewer needs to follow it, which happens when it
    /// was read from a document and is of a kind that is not retained in full.
    #[error("{0} cannot be written")]
    IncompleteAction(&'static str),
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
    /// A place was to be given a name that links to another place of the document use.
    #[error("another destination has the name {0:?}")]
    DestinationNameTaken(String),
    /// The value of a field was read from a document and is of a kind that is not retained.
    #[error("the field's value cannot be written")]
    IncompleteFieldValue,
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
    /// An object was to be transformed by a matrix that cannot be inverted, or is drawn with one.
    #[error("the object cannot be transformed by a matrix without an inverse")]
    UnusableTransform,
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
    /// Every object number is taken.
    #[error("the document has too many objects")]
    TooManyObjects,
    /// A reserved object was never given a value.
    #[error("object {0:?} was reserved but never filled")]
    UnfilledObject(ObjectId),
    /// A reference names no font of this document.
    #[error("object {0:?} is not a font of this document")]
    UnknownFont(ObjectId),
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
    /// Heading levels start at 1.
    #[error("a heading cannot have level 0")]
    InvalidHeadingLevel,
    /// Two structure types have the same name but stand for different standard ones.
    #[error("the structure type {0:?} is already mapped to another one")]
    RoleMappedTwice(PdfName),
    /// The page index is past the end of the document.
    #[error("the document has no page at index {0}")]
    PageOutOfRange(usize),
    /// PDF has no syntax for infinities and NaN.
    #[error("a number is not finite")]
    NonFiniteNumber,
    /// A value of the parser that describes file structure was used as an object.
    #[error("{0:?} is file structure, not an object")]
    NotAnObject(ObjectKind),
    /// The blend mode exists only inside the renderer.
    #[error("PDF has no blend mode {0:?}")]
    UnsupportedBlendMode(BlendMode),
    /// The soft mask mode was not recognized when it was read.
    #[error("unknown soft mask mode")]
    UnsupportedMaskMode,
    /// An inline image cannot be written so that it looks the same.
    #[error("an inline image cannot be written: {0}")]
    InlineImage(#[from] PdfImageError),
    /// A cross-reference table cannot locate objects packed into object streams.
    #[error("a cross-reference table cannot locate an object packed into object stream {0}")]
    PackedObjectInTable(u32),
    /// A length or offset does not fit in the file format.
    #[error("the file is too large")]
    FileTooLarge,
    /// A cross-reference section of the edited file was not usable where the file declares
    /// it, so an incremental update has none to follow. The document can still be rewritten.
    #[error("the source file is damaged and cannot be updated incrementally")]
    NoCrossReferenceSection,
}

/// Only for lengths, counts and offsets in the file. Other conversions, such as those of numbers
/// read from a font, need an error of their own.
impl From<TryFromIntError> for WriteError {
    fn from(_: TryFromIntError) -> Self {
        Self::FileTooLarge
    }
}
