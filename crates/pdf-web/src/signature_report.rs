//! What is found out about the signatures of a document, for the host.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pdf_signature::{
    CertificateList, ChangeKind, ChangePermission, ChangeStatus, Integrity, LaterChange,
    LaterChanges, RemovedSignature, RevocationStatus, SignatureImpact, SignatureRemoval,
    SignatureReport, SignatureValidation, SignatureValidator, SignerCertificate, Trust,
};
use serde::Serialize;

use crate::{
    annotation_overlay::WebAnnotationOverlay,
    document_signing::WebCertificationLevel,
    edit_session::EditSession,
    error::{WebError, WebResult},
};

/// The signatures that the document has, and those that it had.
#[derive(Debug, Clone, Serialize)]
pub struct WebSignatureValidation {
    /// The signatures of the document as it was opened.
    pub signatures: Vec<WebSignature>,
    /// The signatures that were removed by later changes and are still in the file. The document
    /// is not signed by them any more.
    pub removed: Vec<WebRemovedSignature>,
    /// Whether `removed` has all of them. It does not when there are too many.
    pub is_history_complete: bool,
}

/// A signature that the document had.
#[derive(Debug, Clone, Serialize)]
pub struct WebRemovedSignature {
    /// How it was removed.
    pub removal: WebSignatureRemoval,
    /// What the signature was.
    pub signature: WebSignature,
}

/// What became of a signature that was removed.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WebSignatureRemoval {
    /// The document has no form any more.
    FormRemoved,
    /// The form has no field with the name any more.
    FieldRemoved,
    /// The field holds no signature any more.
    Cleared,
    /// The field holds another signature.
    Replaced,
}

/// A signature of the document. Whether it is intact, who signed, whether that is trusted and
/// what was changed since are independent of each other.
#[derive(Debug, Clone, Serialize)]
pub struct WebSignature {
    /// The full name of the signature field.
    pub field: String,
    /// Whether the signed part of the file is as it was signed.
    pub integrity: WebIntegrity,
    /// The certificate that the signature names as that of the signer.
    pub signer: Option<WebSigner>,
    /// Whether the certificate is trusted.
    pub trust: WebTrust,
    /// Whether the certificate was revoked, which is never checked.
    pub revocation: WebRevocation,
    /// The worst that is known of the changes since.
    pub change_status: WebChangeStatus,
    /// The changes since.
    pub changes: Vec<WebChange>,
    /// Which changes the signature permits, if it certifies the document.
    pub certification: Option<WebCertificationLevel>,
    /// The name that the signer claims.
    pub stated_name: Option<String>,
    /// The time of signing that the signer claims, as a PDF date.
    pub stated_time: Option<String>,
    /// The reason that the signer gives.
    pub reason: Option<String>,
    /// The place that the signer gives.
    pub location: Option<String>,
}

/// Whether the signed part of the file is as it was signed.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum WebIntegrity {
    /// It is.
    Intact,
    /// It is not, or the signature does not cover it.
    Broken {
        /// Why, in English.
        reason: String,
    },
    /// That is not known, because something is not supported.
    Unverifiable {
        /// Why, in English.
        reason: String,
    },
}

/// Whether the certificate of the signer is trusted.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum WebTrust {
    /// This was not examined, since the signature is not known to be intact.
    NotEvaluated,
    /// It is, by a certificate of the host.
    Trusted {
        /// The owner of the certificate of the host.
        anchor: String,
    },
    /// It is not.
    Untrusted {
        /// Why, in English.
        reason: String,
    },
    /// That is not known.
    Undetermined {
        /// What is not supported, in English.
        reason: String,
    },
}

/// Whether the certificate was revoked.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WebRevocation {
    /// That was not checked.
    NotChecked,
}

/// The certificate of a signer.
#[derive(Debug, Clone, Serialize)]
pub struct WebSigner {
    /// The name of the owner.
    pub common_name: Option<String>,
    /// All that the certificate says about the owner.
    pub subject: String,
    /// The same about who issued it.
    pub issuer: String,
    /// The serial number in hexadecimal digits.
    pub serial_number: String,
    /// From when it is valid, in seconds since 1970.
    pub not_before: u64,
    /// Until when it is valid, in seconds since 1970.
    pub not_after: u64,
}

/// What is known of the changes since a document was signed, from good to bad.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WebChangeStatus {
    /// There are none.
    Unchanged,
    /// The signature permits all of them.
    Permitted,
    /// Whether the signature permits one of them is not known.
    Undetermined,
    /// The signature does not permit one of them.
    NotPermitted,
}

/// A change since a document was signed.
#[derive(Debug, Clone, Serialize)]
pub struct WebChange {
    /// What was changed.
    pub kind: WebChangeKind,
    /// Whether the signature permits it. Never `unchanged`.
    pub permission: WebChangeStatus,
    /// The full name of the field that was changed, if it was one.
    pub field: Option<String>,
}

/// What was changed.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WebChangeKind {
    /// The value of a field.
    FormFilling,
    /// A signature was added.
    Signing,
    /// Data for validating signatures, or a timestamp of the document.
    ValidationData,
    /// An annotation.
    Annotation,
    /// The title and the like.
    Metadata,
    /// Something about a field other than its value.
    FormStructure,
    /// The form in the XFA format.
    XfaForm,
    /// An existing signature.
    Signature,
    /// What a page shows.
    PageContent,
    /// Which pages there are, and in which order.
    PageOrder,
    /// The tags.
    LogicalStructure,
    /// Something else about the document.
    Document,
    /// The encryption.
    Encryption,
    /// Something that was not understood.
    Unknown,
}

/// What unsaved changes mean for a signature.
#[derive(Debug, Clone, Serialize)]
pub struct WebSignatureImpact {
    /// The full name of the signature field.
    pub field: String,
    /// Whether they break it, or might.
    pub breaks_signature: bool,
    /// The changes.
    pub changes: Vec<WebChange>,
}

impl From<SignatureValidation> for WebSignatureValidation {
    fn from(validation: SignatureValidation) -> Self {
        let signatures = validation.signatures.into_iter();
        let removed = validation.removed.into_iter();
        Self {
            signatures: signatures.map(WebSignature::from).collect(),
            removed: removed.map(WebRemovedSignature::from).collect(),
            is_history_complete: validation.is_history_complete,
        }
    }
}

impl From<RemovedSignature> for WebRemovedSignature {
    fn from(removed: RemovedSignature) -> Self {
        Self {
            removal: match removed.removal {
                SignatureRemoval::FormRemoved => WebSignatureRemoval::FormRemoved,
                SignatureRemoval::FieldRemoved => WebSignatureRemoval::FieldRemoved,
                SignatureRemoval::Cleared => WebSignatureRemoval::Cleared,
                SignatureRemoval::Replaced => WebSignatureRemoval::Replaced,
            },
            signature: removed.report.into(),
        }
    }
}

impl From<SignatureReport> for WebSignature {
    fn from(report: SignatureReport) -> Self {
        Self {
            field: report.field,
            integrity: report.integrity.into(),
            signer: report.signer.map(WebSigner::from),
            trust: report.trust.into(),
            revocation: match report.revocation {
                RevocationStatus::NotChecked => WebRevocation::NotChecked,
            },
            change_status: report.changes.status().into(),
            changes: WebChange::list(report.changes),
            certification: report.certification.map(WebCertificationLevel::from),
            stated_name: report.stated_name,
            stated_time: report.stated_time,
            reason: report.reason,
            location: report.location,
        }
    }
}

impl From<Integrity> for WebIntegrity {
    fn from(integrity: Integrity) -> Self {
        match integrity {
            Integrity::Intact => Self::Intact,
            Integrity::Broken(failure) => Self::Broken {
                reason: failure.to_string(),
            },
            Integrity::Unverifiable(reason) => Self::Unverifiable {
                reason: reason.to_string(),
            },
        }
    }
}

impl From<Trust> for WebTrust {
    fn from(trust: Trust) -> Self {
        match trust {
            Trust::NotEvaluated => Self::NotEvaluated,
            Trust::Trusted { anchor } => Self::Trusted { anchor },
            Trust::Untrusted(reason) => Self::Untrusted {
                reason: reason.to_string(),
            },
            Trust::Undetermined(unsupported) => Self::Undetermined {
                reason: format!("{unsupported} is not supported"),
            },
        }
    }
}

impl From<SignerCertificate> for WebSigner {
    fn from(certificate: SignerCertificate) -> Self {
        let seconds = |time: SystemTime| {
            let since_1970 = time.duration_since(UNIX_EPOCH).unwrap_or_default();
            since_1970.as_secs()
        };
        Self {
            common_name: certificate.common_name,
            subject: certificate.subject,
            issuer: certificate.issuer,
            serial_number: certificate.serial_number,
            not_before: seconds(certificate.not_before),
            not_after: seconds(certificate.not_after),
        }
    }
}

impl WebChange {
    /// Describes `changes`.
    fn list(changes: LaterChanges) -> Vec<Self> {
        changes.changes.into_iter().map(Self::from).collect()
    }
}

impl From<LaterChange> for WebChange {
    fn from(change: LaterChange) -> Self {
        Self {
            kind: change.kind.into(),
            permission: match change.permission {
                ChangePermission::Permitted => WebChangeStatus::Permitted,
                ChangePermission::NotPermitted => WebChangeStatus::NotPermitted,
                ChangePermission::Undetermined => WebChangeStatus::Undetermined,
            },
            field: change.field,
        }
    }
}

impl From<ChangeStatus> for WebChangeStatus {
    fn from(status: ChangeStatus) -> Self {
        match status {
            ChangeStatus::Unchanged => Self::Unchanged,
            ChangeStatus::Permitted => Self::Permitted,
            ChangeStatus::Undetermined => Self::Undetermined,
            ChangeStatus::NotPermitted => Self::NotPermitted,
        }
    }
}

impl From<ChangeKind> for WebChangeKind {
    fn from(kind: ChangeKind) -> Self {
        match kind {
            ChangeKind::FormFilling => Self::FormFilling,
            ChangeKind::Signing => Self::Signing,
            ChangeKind::ValidationData => Self::ValidationData,
            ChangeKind::Annotation => Self::Annotation,
            ChangeKind::Metadata => Self::Metadata,
            ChangeKind::FormStructure => Self::FormStructure,
            ChangeKind::XfaForm => Self::XfaForm,
            ChangeKind::Signature => Self::Signature,
            ChangeKind::PageContent => Self::PageContent,
            ChangeKind::PageOrder => Self::PageOrder,
            ChangeKind::LogicalStructure => Self::LogicalStructure,
            ChangeKind::Document => Self::Document,
            ChangeKind::Encryption => Self::Encryption,
            ChangeKind::Unknown => Self::Unknown,
        }
    }
}

impl From<SignatureImpact> for WebSignatureImpact {
    fn from(impact: SignatureImpact) -> Self {
        Self {
            breaks_signature: impact.breaks_signature(),
            field: impact.field,
            changes: WebChange::list(impact.changes),
        }
    }
}

impl EditSession {
    /// Validates the signatures of the document as it was opened, and returns a
    /// [`WebSignatureValidation`] in JSON. `trusted` are the certificates to trust, and `now` is the time in
    /// milliseconds since 1970.
    ///
    /// # Errors
    /// Fails when a certificate or the file cannot be read, or `now` is not a time.
    pub fn signatures(&self, trusted: Option<&[u8]>, now: f64) -> WebResult<String> {
        let trusted = match trusted {
            Some(trusted) => CertificateList::parse(trusted)?,
            None => CertificateList::default(),
        };
        let now = Duration::try_from_secs_f64(now / 1000.0)
            .ok()
            .and_then(|since_1970| UNIX_EPOCH.checked_add(since_1970))
            .ok_or(WebError::InvalidInput("the current time"))?;
        let validation = SignatureValidator::new(trusted, now).validate(self.opened_document())?;
        let validation = WebSignatureValidation::from(validation);
        Ok(serde_json::to_string(&validation)?)
    }

    /// What saving the changes, with those of `overlay`, after the document as it was opened
    /// means for each of its signatures, as a JSON array of [`WebSignatureImpact`].
    ///
    /// # Errors
    /// Fails when a changed annotation or field cannot be written.
    pub fn signature_impacts(&self, overlay: &WebAnnotationOverlay) -> WebResult<String> {
        let impacts = self.finished_edits(overlay)?.editor.signature_impacts()?;
        let impacts: Vec<_> = impacts.into_iter().map(WebSignatureImpact::from).collect();
        Ok(serde_json::to_string(&impacts)?)
    }
}
