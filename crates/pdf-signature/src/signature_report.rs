//! What is found out about a signature.

use pdf_object_reader::object_id::ObjectId;
use thiserror::Error;

use crate::{
    modification_policy::CertificationLevel, signature_format::SignatureFormat,
    signed_bytes::CoverageError, signer_certificate::SignerCertificate,
};

/// The findings about one signature.
///
/// They answer separate questions. Which combinations a host accepts is up to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureReport {
    /// The full name of the signature field.
    pub field: String,
    /// The format, if it is a supported one.
    pub format: Option<SignatureFormat>,
    /// Whether the signed bytes are what the signer signed.
    pub integrity: Integrity,
    /// The certificate that the signature names, if it includes it. It is only that of the
    /// signer when the signature is intact.
    pub signer: Option<SignerCertificate>,
    /// Whether the certificate leads to a trusted one.
    pub trust: Trust,
    /// Whether the certificates were revoked, which is never checked.
    pub revocation: RevocationStatus,
    /// What was changed after signing.
    pub changes: LaterChanges,
    /// The changes this signature permits, if it certifies the document.
    pub certification: Option<CertificationLevel>,
    /// The name of the signer as the document states it. Nothing proves it.
    pub stated_name: Option<String>,
    /// The time of signing as the document states it, in the form of PDF dates. Nothing proves
    /// it.
    pub stated_time: Option<String>,
    /// The stated reason for signing.
    pub reason: Option<String>,
    /// The stated place of signing.
    pub location: Option<String>,
}

/// Whether the signed bytes are what the signer signed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Integrity {
    /// The holder of the key of the certificate signed exactly these bytes.
    Intact,
    /// That is not so.
    Broken(IntegrityFailure),
    /// This crate cannot tell.
    Unverifiable(UnverifiableReason),
}

/// Why a signature is broken.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum IntegrityFailure {
    /// The signature does not cover what it has to.
    #[error("the signature does not cover the document: {0}")]
    Coverage(#[from] CoverageError),
    /// The signed bytes were changed after signing.
    #[error("the signed content was changed")]
    ContentChanged,
    /// The signature was not made with the key of the certificate, or was changed.
    #[error("the signature does not match the certificate")]
    SignatureMismatch,
    /// The attributes signed along with the document are missing or contradict the signature.
    #[error("the signed attributes contradict the signature")]
    Attributes,
    /// There is something else in the place of the signature.
    #[error("there is unsigned data next to the signature")]
    UnsignedData,
}

/// Why it is not known whether a signature is intact.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum UnverifiableReason {
    /// The format, named here, is not supported.
    #[error("signatures in the format {0} are not supported")]
    Format(String),
    /// An algorithm or key, described here, is not supported.
    #[error("{0} is not supported")]
    Algorithm(String),
    /// The container is damaged, or encoded in a way that is not supported.
    #[error("the signature cannot be read")]
    Container,
    /// The container does not include the certificate of the signer.
    #[error("the certificate of the signer is missing")]
    MissingCertificate,
}

/// Whether the certificate of the signer leads to one that the caller trusts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trust {
    /// It was not evaluated, because the signature is not known to be intact.
    NotEvaluated,
    /// It does.
    Trusted {
        /// The subject of the trusted certificate.
        anchor: String,
    },
    /// It does not.
    Untrusted(UntrustedReason),
    /// It may, but the certificates use something that is not supported, described here.
    Undetermined(String),
}

/// Why a certificate is not trusted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Error)]
pub enum UntrustedReason {
    /// Neither it nor any of its known issuers is among the trusted certificates.
    #[error("the issuer is not trusted")]
    UnknownIssuer,
    /// A certificate that leads to a trusted one was not issued by the one it names, or that
    /// one may not issue certificates.
    #[error("the chain of certificates is not valid")]
    InvalidChain,
    /// One of the certificates is not valid at the time of the validation.
    #[error("a certificate is expired or not valid yet")]
    OutsideValidity,
    /// It is for another use than signing documents.
    #[error("the certificate is not for signing documents")]
    NotForSigning,
}

/// Whether certificates were revoked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevocationStatus {
    /// This is never checked.
    NotChecked,
}

/// What was changed after signing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaterChanges {
    /// The changes, with those of the same kind and field listed once.
    pub changes: Vec<LaterChange>,
}

impl LaterChanges {
    /// What the changes together mean for the signature.
    #[must_use]
    pub fn status(&self) -> ChangeStatus {
        let statuses = self.changes.iter().map(|change| match change.permission {
            ChangePermission::Permitted => ChangeStatus::Permitted,
            ChangePermission::Undetermined => ChangeStatus::Undetermined,
            ChangePermission::NotPermitted => ChangeStatus::NotPermitted,
        });
        statuses.max().unwrap_or(ChangeStatus::Unchanged)
    }

    /// Adds `change`, unless there is such a change already.
    pub(crate) fn add(&mut self, change: LaterChange) {
        let is_known = self
            .changes
            .iter()
            .any(|known| known.kind == change.kind && known.field == change.field);
        if !is_known {
            self.changes.push(change);
        }
    }
}

/// What later changes together mean for a signature, from the best to the worst.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ChangeStatus {
    /// The document is as it was signed.
    Unchanged,
    /// It was only changed in ways the signature permits.
    Permitted,
    /// It was changed, and it is not known whether that is permitted.
    Undetermined,
    /// It was changed in a way the signature does not permit.
    NotPermitted,
}

/// A change made after signing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaterChange {
    /// What was changed.
    pub kind: ChangeKind,
    /// Whether the signature permits it.
    pub permission: ChangePermission,
    /// The full name of the form field it is about.
    pub field: Option<String>,
    /// One of the objects it is about.
    pub object: Option<ObjectId>,
}

/// Whether a signature permits a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangePermission {
    /// It does.
    Permitted,
    /// It does not.
    NotPermitted,
    /// This is not known.
    Undetermined,
}

/// Kinds of changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    /// A form field got another value.
    FormFilling,
    /// A signature was added, or a field for one.
    Signing,
    /// Data for validating signatures later was added, or a document timestamp.
    ValidationData,
    /// An annotation was added, changed or removed.
    Annotation,
    /// The metadata of the document was changed.
    Metadata,
    /// A form field was added or removed, or something other than its value was changed.
    FormStructure,
    /// The form in the XFA format was changed.
    XfaForm,
    /// A signature that was there already was changed or removed.
    Signature,
    /// What pages draw was changed, or how they are displayed.
    PageContent,
    /// Pages were added, removed or put in another order.
    PageOrder,
    /// The tags were changed.
    LogicalStructure,
    /// Something else in the document was changed.
    Document,
    /// The encryption was changed.
    Encryption,
    /// It cannot be told what was changed, or whether anything was. Parts of the file cannot be
    /// read, or are not known to be what was signed.
    Unknown,
}
