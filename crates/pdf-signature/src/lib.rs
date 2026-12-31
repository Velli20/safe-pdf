//! Digital signatures of PDF documents: their validation, and the containers of new ones.
//!
//! [`SignatureValidator`] reads the signatures of a document and answers separate questions
//! about each in a [`SignatureReport`]:
//!
//! - [`Integrity`]: whether the signed bytes are what the signer signed.
//! - [`SignerCertificate`]: whose certificate the signature names.
//! - [`Trust`]: whether that certificate leads to one the caller trusts. No others are trusted,
//!   and none are included.
//! - [`LaterChanges`]: what was changed after signing, and whether the signature permits it.
//!
//! A valid signature needs a good answer to all of them, and what the answer means is up to the
//! caller. An intact signature of an unknown signer is neither valid nor broken.
//!
//! A later change can also remove a signature. As long as that is still in the file, it is one of
//! the [`SignatureValidation::removed`] signatures, apart from those the document has.
//!
//! [`PendingChanges`] tells which signatures changes that are not saved yet would break.
//!
//! [`SigningIdentity`] makes the container of a new signature. The host signs a few bytes with a
//! key that stays outside of this crate.
//!
//! # What is supported
//!
//! Detached CMS signatures (`/ETSI.CAdES.detached` and `/adbe.pkcs7.detached`) with SHA-256,
//! SHA-384 or SHA-512, made with RSA keys from 2048 to 8192 bits or ECDSA on P-256 or P-384.
//! Everything else, which includes all signatures with SHA-1 and document timestamps, is
//! reported as [`Integrity::Unverifiable`].
//!
//! # What is not checked
//!
//! - Whether a certificate was revoked. Neither the network nor revocation data in the document
//!   is used.
//! - When a document was signed. The time in it is what the signer claims, and timestamps in the
//!   signature are not evaluated. Certificates have to be valid at the time the caller gives.
//! - Certificate policies. A chain with name constraints is reported as
//!   [`Trust::Undetermined`].
//! - Whether a file without signatures ever had any. A file that was written anew, or cut off
//!   before the update that added a signature, has no trace of it. The same goes for a signature
//!   whose bytes were overwritten so that it cannot be recognized. Only comparing with another
//!   copy of the file can tell.
//! - More than 64 earlier revisions that a signature seems to have been added in, and more than
//!   64 removed signatures. [`SignatureValidation::is_history_complete`] tells when that happens.
//! - What a permitted change looks like. A new signature or annotation can cover the content of
//!   a page.

mod certificate_list;
mod certificate_path;
mod change_analysis;
mod container_draft;
mod digest_algorithm;
mod document_changes;
mod document_state;
mod form_changes;
mod form_nodes;
mod modification_policy;
mod page_changes;
mod pending_changes;
mod public_key;
mod signature_container;
mod signature_dictionary;
mod signature_field;
mod signature_format;
mod signature_history;
mod signature_report;
mod signature_validation;
mod signature_validator;
mod signed_bytes;
mod signer_certificate;
mod signing_certificate;
mod state_roles;

pub use certificate_list::{CertificateError, CertificateList};
pub use container_draft::{ContainerDraft, SigningAlgorithm, SigningError, SigningIdentity};
pub use document_state::DocumentState;
pub use modification_policy::CertificationLevel;
pub use pending_changes::{PendingChanges, SignatureImpact};
pub use signature_format::SignatureFormat;
pub use signature_report::{
    ChangeKind, ChangePermission, ChangeStatus, Integrity, IntegrityFailure, LaterChange,
    LaterChanges, RevocationStatus, SignatureReport, Trust, UntrustedReason, UnverifiableReason,
};
pub use signature_validation::{RemovedSignature, SignatureRemoval, SignatureValidation};
pub use signature_validator::SignatureValidator;
pub use signed_bytes::CoverageError;
pub use signer_certificate::SignerCertificate;
