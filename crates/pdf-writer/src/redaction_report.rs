//! What became of a redaction.

use pdf_object_reader::object_id::ObjectId;
use thiserror::Error;

/// What was removed from a document and what the check of the written file covered.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct RedactionReport {
    /// The glyphs removed from pages, forms, patterns and annotations.
    pub glyphs: usize,
    /// The images of which pixels were overwritten.
    pub overwritten_images: usize,
    /// The images that were removed as a whole.
    pub removed_images: usize,
    /// The paths that were cut or removed.
    pub paths: usize,
    /// The annotations that were removed, including the widgets of fields.
    pub annotations: usize,
    /// The form fields that were removed.
    pub fields: usize,
    /// The strings that text was removed from: tags, bookmarks, metadata, field values and others.
    pub strings: usize,
    /// The structure elements that lost their alternative texts, since they describe content that
    /// was removed.
    pub tags: usize,
    /// The metadata streams and other descriptions that were removed as a whole.
    pub metadata: usize,
    /// The attached files that were removed.
    pub removed_attachments: usize,
    /// The attached files that were kept without looking into them.
    pub kept_attachments: usize,
    /// The glyphs that were kept without knowing what they stand for.
    pub unreadable_glyphs: usize,
    /// The images of the written file. Text that they show was not searched for.
    pub unsearched_images: usize,
    /// The objects of the written file that were checked.
    pub checked_objects: usize,
}

/// Why a document cannot be saved without what was to be removed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum RedactionProblem {
    /// There is no such page, or the area is empty or not convex.
    #[error("area {0} is not a convex area of a page")]
    InvalidArea(usize),
    /// A text to remove is empty.
    #[error("text {0} is empty")]
    EmptyText(usize),
    /// The document is encrypted, and the new file would not be.
    /// [`Redaction::decrypts`](crate::Redaction::decrypts) decides.
    #[error("the document is encrypted, and the new file would not be")]
    LostEncryption,
    /// A font does not tell what its glyphs stand for, so text cannot be searched for.
    /// [`Redaction::keeps_unreadable_text`](crate::Redaction::keeps_unreadable_text) decides.
    #[error("object {} shows {glyphs} glyphs that cannot be read as text", .object.number)]
    UnreadableText {
        /// The object holding the content.
        object: ObjectId,
        /// How many.
        glyphs: usize,
    },
    /// The font of a text cannot be used, so it is not known where its glyphs are.
    #[error("object {} shows text whose place is not known", .0.number)]
    UnplacedText(ObjectId),
    /// Text is drawn with glyphs that are themselves drawn from text or shared objects.
    #[error("object {} shows text with glyphs that draw other content", .0.number)]
    ComposedGlyphs(ObjectId),
    /// Something in an area is painted with a pattern or shading that cannot be cut.
    #[error("object {} paints an area with a pattern or shading that cannot be divided", .0.number)]
    IndivisiblePaint(ObjectId),
    /// An image in an area cannot be decoded, or not be written again.
    #[error("an image drawn by object {} cannot be overwritten: {reason}", .object.number)]
    Image {
        /// The object holding the content that draws it.
        object: ObjectId,
        /// Why.
        reason: String,
    },
    /// Contents are nested too deeply, or drawn too often.
    #[error("object {} nests too much content", .0.number)]
    NestedContent(ObjectId),
    /// Tags are damaged, so it is not known what they describe.
    #[error("the structure tree is damaged")]
    DamagedTags,
    /// Text from an area is also in another object.
    /// [`Redaction::repeated_text`](crate::Redaction::repeated_text) decides.
    #[error("object {} of the new file repeats text from an area", .0.number)]
    RepeatedText(ObjectId),
    /// Content that was redacted in one place is still drawn in another.
    /// [`Redaction::keeps_shared_content`](crate::Redaction::keeps_shared_content) decides.
    #[error("object {} of the new file still has the original of redacted content", .0.number)]
    SharedContent(ObjectId),
    /// Content of the original file is drawn in several places, and is not redacted in the same way
    /// in all of them. [`Redaction::keeps_shared_content`](crate::Redaction::keeps_shared_content) decides.
    #[error("object {} is drawn in several places that are not all redacted alike", .0.number)]
    DividedContent(ObjectId),
    /// Files are attached.
    /// [`Redaction::attachments`](crate::Redaction::attachments) decides.
    #[error("{0} attached files are not searched")]
    Attachments(usize),
    /// A name in the file contains a text to remove.
    /// [`Redaction::kept_names`](crate::Redaction::kept_names) decides.
    #[error("object {} of the new file has the name {name:?}", .object.number)]
    Name {
        /// The object.
        object: ObjectId,
        /// The name.
        name: String,
    },
    /// The new file cannot be read back completely.
    #[error("the new file cannot be checked: {0}")]
    Unchecked(String),
    /// The check found a text to remove in the new file.
    #[error("object {} of the new file still has a text to remove", .0.number)]
    RemainingText(ObjectId),
    /// The check found something in an area of the new file.
    #[error("page {0} of the new file still has content in an area")]
    RemainingContent(usize),
}
