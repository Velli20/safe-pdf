//! Text in paragraphs that the browser host finds and replaces.

use pdf_page_content::{ParagraphId, ParagraphMatch, ParagraphSpan};
use pdf_writer::{RefusedReplacement, ReplacementReport};
use serde::{Deserialize, Serialize};

use crate::{edit_session::EditedPages, paragraph::WebParagraphId, text_search::WebTextMatch};

/// Part of a paragraph. It is only valid until the page changes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebParagraphSpan {
    /// The paragraph.
    pub paragraph: WebParagraphId,
    /// The index of its first character, among the Unicode characters of the paragraph.
    pub start: usize,
    /// The index after the last one.
    pub end: usize,
}

impl From<ParagraphSpan> for WebParagraphSpan {
    fn from(span: ParagraphSpan) -> Self {
        let ParagraphId { column, index } = span.paragraph;
        Self {
            paragraph: WebParagraphId { column, index },
            start: span.characters.start,
            end: span.characters.end,
        }
    }
}

impl From<WebParagraphSpan> for ParagraphSpan {
    fn from(span: WebParagraphSpan) -> Self {
        let WebParagraphId { column, index } = span.paragraph;
        Self {
            paragraph: ParagraphId { column, index },
            characters: span.start..span.end,
        }
    }
}

/// A place where searched text occurs in a paragraph.
#[derive(Debug, Clone, Serialize)]
pub struct WebParagraphMatch {
    /// Where it is in the content.
    #[serde(flatten)]
    pub span: WebParagraphSpan,
    /// The text there, and where it is on the page.
    #[serde(flatten)]
    pub found: WebTextMatch,
}

impl From<ParagraphMatch> for WebParagraphMatch {
    fn from(found: ParagraphMatch) -> Self {
        Self {
            span: found.span.into(),
            found: found.found.into(),
        }
    }
}

/// The document after text was replaced.
pub struct ReplacedText {
    /// The pages that the step affected.
    pub edited: EditedPages,
    /// What was replaced, and what was not.
    pub report: ReplacementReport,
}

/// What became of the text that the host asked to replace.
#[derive(Debug, Clone, Serialize)]
pub struct WebReplacementReport {
    /// The numbers of the pages to render again.
    pub pages: Vec<u32>,
    /// How many places have the new text.
    pub replaced: usize,
    /// Those that stay as they were.
    pub refused: Vec<WebRefusedReplacement>,
}

/// Places in one paragraph whose text could not be replaced.
#[derive(Debug, Clone, Serialize)]
pub struct WebRefusedReplacement {
    /// The places, as they were before the others were replaced.
    pub spans: Vec<WebParagraphSpan>,
    /// Why they could not.
    pub reason: String,
}

impl WebReplacementReport {
    /// Describes `report` for the host, which has to render `pages` again.
    pub(crate) fn new(report: ReplacementReport, pages: Vec<u32>) -> Self {
        Self {
            pages,
            replaced: report.replaced,
            refused: report.refused.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<RefusedReplacement> for WebRefusedReplacement {
    fn from(refused: RefusedReplacement) -> Self {
        Self {
            spans: refused.spans.into_iter().map(Into::into).collect(),
            reason: refused.reason.to_string(),
        }
    }
}
