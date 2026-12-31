//! What to remove from a document for good.

use std::collections::BTreeSet;

use pdf_graphics::quad::Quad;
use pdf_page_content::TextQuery;

use crate::color::ColorSpec;

/// What [`DocumentEditor::save_redacted`](crate::DocumentEditor::save_redacted) removes, and what
/// it does where only the caller can decide.
///
/// Every decision starts out as refusing to save.
#[derive(Debug, Clone, PartialEq)]
pub struct Redaction {
    /// The areas of pages from which everything is removed.
    pub areas: Vec<RedactionArea>,
    /// The texts that are removed wherever the document has them.
    pub texts: Vec<TextQuery>,
    /// The color of the boxes drawn where something was removed; `None` for no boxes.
    pub mark: Option<ColorSpec>,
    /// What happens to text from [`Self::areas`] that tags, bookmarks, metadata, form fields or
    /// annotations repeat.
    pub repeated_text: RepeatedText,
    /// What happens when content that an area covers part of is also drawn elsewhere.
    pub shared_content: SharedContent,
    /// What happens to attached files.
    pub attachments: AttachedFiles,
    /// What happens when text cannot be searched, because its font does not tell what its glyphs
    /// stand for.
    pub unreadable_text: UnreadableText,
    /// Names in the file, such as those of layers and spot colors, that may contain one of
    /// [`Self::texts`]. Others that do are a problem, since replacing them could change what the
    /// document shows.
    pub kept_names: BTreeSet<String>,
}

impl Default for Redaction {
    /// Removes nothing yet, and marks what is removed in black.
    fn default() -> Self {
        Self {
            areas: Vec::new(),
            texts: Vec::new(),
            mark: Some(ColorSpec::Gray(0.0)),
            repeated_text: RepeatedText::default(),
            shared_content: SharedContent::default(),
            attachments: AttachedFiles::default(),
            unreadable_text: UnreadableText::default(),
            kept_names: BTreeSet::new(),
        }
    }
}

/// An area of a page to remove everything from.
#[derive(Debug, Clone, PartialEq)]
pub struct RedactionArea {
    /// The index of the page.
    pub page: usize,
    /// The area in page space: the default user space of the page, before its `/Rotate`. It has to
    /// be convex.
    pub quad: Quad,
}

/// What happens to text from areas that is repeated where no page shows it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RepeatedText {
    /// Saving fails.
    #[default]
    Refuse,
    /// It stays.
    Keep,
    /// It is removed there too.
    Remove,
}

/// What happens when the original of redacted content is still used elsewhere.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SharedContent {
    /// Saving fails.
    #[default]
    Refuse,
    /// The other uses stay as they are, and with them what was removed from this one.
    Keep,
}

/// What happens to attached files, which are not searched.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AttachedFiles {
    /// Saving a document that has some fails.
    #[default]
    Refuse,
    /// They are removed.
    Remove,
    /// They stay.
    Keep,
}

/// What happens when there is text that cannot be searched.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum UnreadableText {
    /// Saving fails.
    #[default]
    Refuse,
    /// It stays, and the report counts it.
    Keep,
}
