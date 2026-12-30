//! What copying pages changed about them.

/// What is not the same on copied pages as on the originals.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageCopyReport {
    /// The form fields that got another name, because the document has one with theirs.
    pub renamed_fields: Vec<RenamedField>,
    /// The names, in the original, of the signature fields whose signature was left out. It
    /// would not be valid for the copy.
    pub unsigned_fields: Vec<String>,
    /// The number of links that lead nowhere, because the page they led to was not copied.
    pub lost_links: usize,
    /// Whether the pages were tagged with their logical structure, which is not copied.
    pub lost_tags: bool,
}

/// A form field whose copy has another name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenamedField {
    /// The full name of the original.
    pub from: String,
    /// The full name of the copy.
    pub to: String,
}
