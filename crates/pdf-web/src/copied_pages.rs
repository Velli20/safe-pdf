//! What the browser host learns about copied pages.

use pdf_writer::{PageCopyReport, RenamedField};
use serde::Serialize;

use crate::error::WebResult;

/// Pages that were added as copies of others, and what is not the same on them.
#[derive(Debug, Clone, Serialize)]
pub struct CopiedPages {
    /// The numbers of the copies, in their order.
    pub pages: Vec<u32>,
    /// The form fields that got another name, because the document has one with theirs.
    pub renamed_fields: Vec<CopiedFieldName>,
    /// The names, in the original, of the signature fields whose signature was left out.
    pub unsigned_fields: Vec<String>,
    /// The number of links that lead nowhere, because the page they led to was not copied.
    pub lost_links: usize,
    /// Whether the pages were tagged with their logical structure, which is not copied.
    pub lost_tags: bool,
}

/// The name of a form field whose copy has another one.
#[derive(Debug, Clone, Serialize)]
pub struct CopiedFieldName {
    /// The full name of the original.
    pub from: String,
    /// The full name of the copy.
    pub to: String,
}

impl CopiedPages {
    /// Describes the copies with the numbers `pages`.
    pub(crate) fn new(pages: Vec<u32>, report: PageCopyReport) -> Self {
        let PageCopyReport {
            renamed_fields,
            unsigned_fields,
            lost_links,
            lost_tags,
        } = report;
        Self {
            pages,
            renamed_fields: renamed_fields
                .into_iter()
                .map(|RenamedField { from, to }| CopiedFieldName { from, to })
                .collect(),
            unsigned_fields,
            lost_links,
            lost_tags,
        }
    }

    /// Encodes this in JSON.
    ///
    /// # Errors
    /// Fails when that is not possible.
    pub fn to_json(&self) -> WebResult<String> {
        Ok(serde_json::to_string(self)?)
    }
}
