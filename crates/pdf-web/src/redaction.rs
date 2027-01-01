//! Requests to remove content for good, and what was removed.

use pdf_writer::{
    AttachedFiles, ColorSpec, EncryptionSettings, Permissions, Redaction, RedactionArea,
    RedactionReport, RepeatedText, SaveOptions, SharedContent, UnreadableText,
};
use serde::{Deserialize, Serialize};

use crate::{
    error::{WebError, WebResult},
    page_order::PageOrder,
    text_search::WebTextQuery,
    web_quad::WebQuad,
};

/// What to remove from a document, as the host sends it in JSON. Unknown entries are errors, since
/// they can be misspelled requests.
///
/// Saving fails when there is something that needs a decision which was left out.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebRedaction {
    /// The areas of pages from which everything is removed.
    #[serde(default)]
    pub areas: Vec<WebRedactionArea>,
    /// The texts that are removed wherever the document has them.
    #[serde(default)]
    pub texts: Vec<WebTextQuery>,
    /// The red, green and blue components, from 0 to 1, of the boxes for what is removed. They are
    /// black when it is left out, and there are none when it is `null`.
    #[serde(default = "WebRedaction::black")]
    pub mark: Option<[f32; 3]>,
    /// What happens to text of an area that tags, bookmarks, metadata, fields or annotations
    /// repeat.
    #[serde(default)]
    pub repeated_text: Option<WebDecision>,
    /// What happens to attached files, which are not searched.
    #[serde(default)]
    pub attachments: Option<WebDecision>,
    /// Whether content that an area covers can stay where it is drawn elsewhere.
    #[serde(default)]
    pub keeps_shared_content: bool,
    /// Whether text can stay that cannot be searched, because its font does not tell what it says.
    #[serde(default)]
    pub keeps_unreadable_text: bool,
    /// The names of layers, colors and others that can stay although one of the texts is in them.
    #[serde(default)]
    pub kept_names: Vec<String>,
    /// The password of the new file. An encrypted document needs one, or `decrypts`.
    #[serde(default)]
    pub password: Option<String>,
    /// Whether the new file of an encrypted document can do without a password.
    #[serde(default)]
    pub decrypts: bool,
}

/// An area of a page to remove everything from.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebRedactionArea {
    /// The number of the page.
    pub page: u32,
    /// The area in page space, such as one of those that a search or selection returns.
    pub quad: WebQuad,
}

/// What to do with something that needs a decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebDecision {
    /// It stays.
    Keep,
    /// It is removed.
    Remove,
}

impl WebRedaction {
    /// Decodes a request from JSON.
    ///
    /// # Errors
    /// Fails when `json` is not one.
    pub fn from_json(json: &str) -> WebResult<Self> {
        Ok(serde_json::from_str(json)?)
    }

    /// The color of the boxes when none is stated.
    fn black() -> Option<[f32; 3]> {
        Some([0.0; 3])
    }

    /// How the new file is written, for a document that is encrypted or not.
    ///
    /// # Errors
    /// Fails when it would lose its encryption without being asked to.
    pub(crate) fn save_options(&self, is_encrypted: bool) -> WebResult<SaveOptions> {
        if is_encrypted && self.password.is_none() && !self.decrypts {
            return Err(WebError::InvalidInput(
                "the redacted file of an encrypted document needs a password",
            ));
        }
        let encryption = self.password.as_ref().map(|password| EncryptionSettings {
            user_password: password.clone(),
            owner_password: password.clone(),
            permissions: Permissions::all(),
            encrypt_metadata: true,
        });
        Ok(SaveOptions {
            encryption,
            ..SaveOptions::default()
        })
    }

    /// The request for a document with its pages in `order`.
    ///
    /// # Errors
    /// Fails when the document does not have one of the pages.
    pub(crate) fn to_redaction(&self, order: &PageOrder) -> WebResult<Redaction> {
        let areas = self.areas.iter().map(|area| {
            Ok(RedactionArea {
                page: order.position(area.page)?,
                quad: area.quad.into(),
            })
        });
        Ok(Redaction {
            areas: areas.collect::<WebResult<_>>()?,
            texts: self.texts.iter().cloned().map(Into::into).collect(),
            mark: self.mark.map(ColorSpec::Rgb),
            repeated_text: match self.repeated_text {
                Some(WebDecision::Keep) => RepeatedText::Keep,
                Some(WebDecision::Remove) => RepeatedText::Remove,
                None => RepeatedText::Refuse,
            },
            shared_content: if self.keeps_shared_content {
                SharedContent::Keep
            } else {
                SharedContent::Refuse
            },
            attachments: match self.attachments {
                Some(WebDecision::Keep) => AttachedFiles::Keep,
                Some(WebDecision::Remove) => AttachedFiles::Remove,
                None => AttachedFiles::Refuse,
            },
            unreadable_text: if self.keeps_unreadable_text {
                UnreadableText::Keep
            } else {
                UnreadableText::Refuse
            },
            kept_names: self.kept_names.iter().cloned().collect(),
        })
    }
}

/// A new file without what was to be removed.
pub struct RedactedDocument {
    /// The file.
    pub file: Vec<u8>,
    /// What was removed and checked.
    pub report: RedactionReport,
}

/// What was removed and checked, as the host gets it in JSON.
#[derive(Debug, Clone, Serialize)]
pub struct WebRedactionReport {
    /// The glyphs that were removed.
    pub glyphs: usize,
    /// The images of which pixels were overwritten.
    pub overwritten_images: usize,
    /// The images that were removed as a whole.
    pub removed_images: usize,
    /// The paths that were cut or removed.
    pub paths: usize,
    /// The annotations that were removed.
    pub annotations: usize,
    /// The form fields that were removed.
    pub fields: usize,
    /// The strings that text was removed from.
    pub strings: usize,
    /// The structure elements that lost their alternative texts.
    pub tags: usize,
    /// The metadata streams that were removed as a whole.
    pub metadata: usize,
    /// The attached files that were removed.
    pub removed_attachments: usize,
    /// The attached files that stay and were not searched.
    pub kept_attachments: usize,
    /// The glyphs that stay although it is not known what they stand for.
    pub unreadable_glyphs: usize,
    /// The images that stay. Text that they show was not searched for.
    pub unsearched_images: usize,
    /// The objects of the new file that were checked.
    pub checked_objects: usize,
}

impl From<RedactionReport> for WebRedactionReport {
    fn from(report: RedactionReport) -> Self {
        Self {
            glyphs: report.glyphs,
            overwritten_images: report.overwritten_images,
            removed_images: report.removed_images,
            paths: report.paths,
            annotations: report.annotations,
            fields: report.fields,
            strings: report.strings,
            tags: report.tags,
            metadata: report.metadata,
            removed_attachments: report.removed_attachments,
            kept_attachments: report.kept_attachments,
            unreadable_glyphs: report.unreadable_glyphs,
            unsearched_images: report.unsearched_images,
            checked_objects: report.checked_objects,
        }
    }
}
