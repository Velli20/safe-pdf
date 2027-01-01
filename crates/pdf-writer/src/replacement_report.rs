//! What became of changes to parts of paragraphs.

use pdf_page_content::ParagraphSpan;

use crate::error::WriteError;

/// What [`PageContentEditor::replace_text_reflowed`](crate::PageContentEditor::replace_text_reflowed)
/// or [`PageContentEditor::restyle_text_reflowed`](crate::PageContentEditor::restyle_text_reflowed)
/// did.
#[derive(Debug, Default)]
pub struct ReplacementReport {
    /// How many parts of paragraphs have the new text or look.
    pub replaced: usize,
    /// Those that stay as they were.
    pub refused: Vec<RefusedReplacement>,
}

/// Parts of a paragraph that could not be changed.
#[derive(Debug)]
pub struct RefusedReplacement {
    /// The parts, which are all in the same paragraph.
    pub spans: Vec<ParagraphSpan>,
    /// Why they could not.
    pub reason: WriteError,
}
