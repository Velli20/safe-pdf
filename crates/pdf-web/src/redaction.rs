//! Requests to remove content for good, and what was removed.

use pdf_writer::{
    ColorSpec, EncryptionSettings, Redaction, RedactionArea, RedactionReport, Retention,
    SaveOptions,
};
use serde::Deserialize;

use crate::{
    error::WebResult, page_order::PageOrder, text_search::WebTextQuery, web_quad::WebQuad,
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
    pub repeated_text: Option<Retention>,
    /// What happens to attached files, which are not searched.
    #[serde(default)]
    pub attachments: Option<Retention>,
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

    /// How the new file is written.
    pub(crate) fn save_options(&self) -> SaveOptions {
        let password = self.password.as_deref();
        SaveOptions {
            encryption: password.map(EncryptionSettings::with_password),
            ..SaveOptions::default()
        }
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
            repeated_text: self.repeated_text,
            attachments: self.attachments,
            keeps_shared_content: self.keeps_shared_content,
            keeps_unreadable_text: self.keeps_unreadable_text,
            decrypts: self.decrypts,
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
