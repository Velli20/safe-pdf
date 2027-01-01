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
    /// What becomes of text from [`Self::areas`] that tags, bookmarks, metadata, form fields or
    /// annotations repeat. Saving fails when there is some and this is `None`.
    pub repeated_text: Option<Retention>,
    /// What becomes of attached files, which are not searched. Saving fails when there are some
    /// and this is `None`.
    pub attachments: Option<Retention>,
    /// Whether content that an area covers part of can stay where it is also drawn elsewhere, and
    /// with it what was removed in the area.
    pub keeps_shared_content: bool,
    /// Whether text can stay that cannot be searched, because its font does not tell what its
    /// glyphs stand for. The report counts it.
    pub keeps_unreadable_text: bool,
    /// Whether the new file of an encrypted document can do without encryption.
    pub decrypts: bool,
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
            repeated_text: None,
            attachments: None,
            keeps_shared_content: false,
            keeps_unreadable_text: false,
            decrypts: false,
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

/// What becomes of something that a redaction has to decide about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum Retention {
    /// It stays.
    Keep,
    /// It is removed.
    Remove,
}
