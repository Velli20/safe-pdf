//! Signing with keys that stay with the host.
//!
//! Browsers sign asynchronously, so this takes two steps: the document is prepared, and once the
//! host has signed the bytes, the signature is put into it.

use std::collections::BTreeSet;

use pdf_signature::{CertificateList, ContainerDraft, SigningAlgorithm, SigningIdentity};
use pdf_writer::{
    CertificationLevel, PdfDate, PreparedSignature, SignatureFormat, SignatureRequest,
};
use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::*;

use crate::{
    annotation_overlay::WebAnnotationOverlay,
    browser_entropy::BrowserEntropy,
    edit_session::{EditSession, FinishedEdits, SavedDocument},
    error::{WebError, WebResult},
    interop::WebSavedDocument,
};

/// A signature to add, as the host sends it in JSON.
#[derive(Debug, Clone, Deserialize)]
pub struct WebSignatureRequest {
    /// The full name of the field to sign. A new field without an appearance is added when the
    /// document has none with this name.
    pub field_name: String,
    /// When the document is signed.
    pub signed_at: WebSigningTime,
    /// Why it is signed.
    #[serde(default)]
    pub reason: Option<String>,
    /// Where it is signed.
    #[serde(default)]
    pub location: Option<String>,
    /// Which later changes are permitted, for the first signature of a document.
    #[serde(default)]
    pub certification: Option<WebCertificationLevel>,
}

/// The time of signing, in the time zone of the signer.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct WebSigningTime {
    /// The year.
    pub year: u16,
    /// The month, from 1.
    pub month: u8,
    /// The day of the month, from 1.
    pub day: u8,
    /// The hour, from 0 to 23.
    pub hour: u8,
    /// The minute.
    pub minute: u8,
    /// The second.
    pub second: u8,
    /// Minutes ahead of UTC, which is the opposite of what `Date.getTimezoneOffset` returns.
    pub utc_offset_minutes: i16,
}

/// Which changes a certifying signature permits.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebCertificationLevel {
    /// None.
    NoChanges,
    /// Filling in fields and signing.
    FormFilling,
    /// The same, and changing annotations.
    FormFillingAndAnnotations,
}

impl From<WebSignatureRequest> for SignatureRequest {
    fn from(request: WebSignatureRequest) -> Self {
        let WebSignatureRequest {
            field_name,
            signed_at,
            reason,
            location,
            certification,
        } = request;
        Self {
            format: SignatureFormat::Pades,
            field_name,
            signed_at: signed_at.into(),
            reason,
            location,
            certification: certification.map(CertificationLevel::from),
        }
    }
}

impl From<WebSigningTime> for PdfDate {
    fn from(time: WebSigningTime) -> Self {
        let WebSigningTime {
            year,
            month,
            day,
            hour,
            minute,
            second,
            utc_offset_minutes,
        } = time;
        Self {
            year,
            month,
            day,
            hour,
            minute,
            second,
            utc_offset_minutes,
        }
    }
}

impl From<WebCertificationLevel> for CertificationLevel {
    fn from(level: WebCertificationLevel) -> Self {
        match level {
            WebCertificationLevel::NoChanges => Self::NoChanges,
            WebCertificationLevel::FormFilling => Self::FormFilling,
            WebCertificationLevel::FormFillingAndAnnotations => Self::FormFillingAndAnnotations,
        }
    }
}

impl From<CertificationLevel> for WebCertificationLevel {
    fn from(level: CertificationLevel) -> Self {
        match level {
            CertificationLevel::NoChanges => Self::NoChanges,
            CertificationLevel::FormFilling => Self::FormFilling,
            CertificationLevel::FormFillingAndAnnotations => Self::FormFillingAndAnnotations,
        }
    }
}

/// The parameters with which Web Crypto imports the key and signs.
#[derive(Debug, Serialize)]
struct WebCryptoAlgorithm {
    /// The algorithm.
    name: &'static str,
    /// The digest algorithm.
    hash: &'static str,
    /// The curve of the key, if it is on one.
    #[serde(rename = "namedCurve", skip_serializing_if = "Option::is_none")]
    named_curve: Option<&'static str>,
}

impl From<SigningAlgorithm> for WebCryptoAlgorithm {
    fn from(algorithm: SigningAlgorithm) -> Self {
        match algorithm {
            SigningAlgorithm::RsaSha256 => Self {
                name: "RSASSA-PKCS1-v1_5",
                hash: "SHA-256",
                named_curve: None,
            },
            SigningAlgorithm::EcdsaP256Sha256 => Self {
                name: "ECDSA",
                hash: "SHA-256",
                named_curve: Some("P-256"),
            },
            SigningAlgorithm::EcdsaP384Sha384 => Self {
                name: "ECDSA",
                hash: "SHA-384",
                named_curve: Some("P-384"),
            },
        }
    }
}

/// A complete document that waits for the host to sign it.
///
/// It is independent of the document it was made from, which can be changed or closed.
#[wasm_bindgen]
pub struct WebPreparedSignature {
    /// The document with room for the signature.
    document: PreparedSignature,
    /// What the signature is put into.
    container: ContainerDraft,
    /// The names that renamed fields had and that scripts still use.
    names_in_scripts: BTreeSet<String>,
}

#[wasm_bindgen]
impl WebPreparedSignature {
    /// The bytes to sign. They are not a digest: `crypto.subtle.sign` computes that itself.
    pub fn bytes_to_sign(&self) -> Vec<u8> {
        self.container.bytes_to_sign().to_vec()
    }

    /// The algorithm to sign with, as JSON that both `crypto.subtle.importKey` and
    /// `crypto.subtle.sign` accept once it is parsed.
    pub fn algorithm(&self) -> Result<String, JsValue> {
        let algorithm = WebCryptoAlgorithm::from(self.container.algorithm());
        serde_json::to_string(&algorithm).map_err(|error| JsValue::from_str(&error.to_string()))
    }

    /// Puts `signature`, as `crypto.subtle.sign` returns it, into the document. Fails when it
    /// was not made with the key of the certificate. Releases this object.
    pub fn finish(self, signature: Vec<u8>) -> Result<WebSavedDocument, JsValue> {
        self.complete(&signature)
            .map(WebSavedDocument::from_saved)
            .map_err(|error| JsValue::from_str(&error.to_string()))
    }
}

impl WebPreparedSignature {
    /// Puts `signature` into the document.
    ///
    /// # Errors
    /// Fails when it was not made with the key of the certificate.
    fn complete(self, signature: &[u8]) -> WebResult<SavedDocument> {
        let container = self.container.finish(signature)?;
        Ok(SavedDocument {
            file: self.document.finish(&container)?,
            keeps_removed_content: true,
            names_in_scripts: self.names_in_scripts,
        })
    }
}

impl EditSession {
    /// Prepares signing the document with its changes and those of `overlay`. `request` is a
    /// [`WebSignatureRequest`] in JSON, and `certificates` starts with that of the signer.
    ///
    /// # Errors
    /// Fails when the request or a certificate cannot be read, its key is not supported, the
    /// field cannot be signed, or a change cannot be written.
    pub fn prepare_signature(
        &self,
        overlay: &WebAnnotationOverlay,
        request: &str,
        certificates: &[u8],
    ) -> WebResult<WebPreparedSignature> {
        let request: WebSignatureRequest = serde_json::from_str(request)?;
        let identity = SigningIdentity::new(CertificateList::parse(certificates)?)?;
        let reserved_len = identity.max_container_len()?;
        let FinishedEdits {
            editor,
            names_in_scripts,
        } = self.finished_edits(overlay)?;
        let document = editor
            .prepare_signature(&request.into(), reserved_len, &mut BrowserEntropy)
            .map_err(WebError::from)?;
        let container = identity.draft(document.signed_ranges())?;
        Ok(WebPreparedSignature {
            document,
            container,
            names_in_scripts,
        })
    }
}
