//! Validation of the signatures in a document.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pdf_document::{
    document::PdfDocument, document_origin::DocumentOrigin, document_revision::DocumentRevision,
    error::PdfReaderError,
};
use pdf_object_reader::pdf_name::PdfName;

use crate::{
    certificate_list::CertificateList,
    certificate_path::PathFinder,
    change_analysis::ChangeAnalysis,
    document_state::DocumentState,
    modification_policy::ModificationPolicy,
    signature_container::SignatureContainer,
    signature_dictionary::SignatureDictionary,
    signature_field::SignatureField,
    signature_history::SignatureHistory,
    signature_report::{
        ChangeKind, Integrity, LaterChange, LaterChanges, RevocationStatus, SignatureReport, Trust,
        UnverifiableReason,
    },
    signature_validation::{RemovedSignature, SignatureValidation},
    signed_bytes::{CoverageError, SignedBytes},
    signer_certificate::SignerCertificate,
};

/// Validates the signatures of documents.
#[derive(Debug, Clone)]
pub struct SignatureValidator {
    /// The certificates that are trusted, of signers or of those who issued theirs.
    trusted: CertificateList,
    /// The time at which certificates have to be valid, since 1970.
    time: Duration,
}

impl SignatureValidator {
    /// Trusts the certificates `trusted` and those issued by them, as of `time`.
    ///
    /// That is usually the current time, which this crate does not know. When documents were
    /// signed is only what their signers claim.
    #[must_use]
    pub fn new(trusted: CertificateList, time: SystemTime) -> Self {
        Self {
            trusted,
            time: time.duration_since(UNIX_EPOCH).unwrap_or_default(),
        }
    }

    /// Validates the signatures of `document` as it was read, from the first to the last one.
    /// Fields that are not signed are left out.
    ///
    /// Signatures that later changes removed are listed separately. They are found only while
    /// they are in the file: one that was written anew, or cut off before the update that added
    /// a signature, looks as if it had never been signed. At most 64 earlier revisions are read
    /// for this, and at most 64 signatures are listed.
    ///
    /// # Errors
    /// Fails when the file cannot be read.
    pub fn validate(&self, document: &PdfDocument) -> Result<SignatureValidation, PdfReaderError> {
        let file = document.origin();
        let newest = DocumentRevision::read(file, file.bytes().len())?;
        let fields = SignatureField::list(&DocumentState::from(&newest));
        let reports = fields.iter().map(|field| {
            let validation = Validation {
                file,
                newest: &newest,
                policy: field.policy(&fields),
                field,
            };
            validation.report(self)
        });
        let signatures = reports.collect();
        let history = SignatureHistory::read(file, &newest, &fields);
        let removed = history.removed.into_iter().map(|earlier| {
            let validation = Validation {
                file,
                newest: &newest,
                policy: earlier.policy,
                field: &earlier.field,
            };
            RemovedSignature {
                removal: earlier.removal,
                report: validation.removal_report(self),
            }
        });
        Ok(SignatureValidation {
            signatures,
            removed: removed.collect(),
            is_history_complete: !history.is_cut_off,
        })
    }
}

/// The validation of one signature.
struct Validation<'a> {
    /// The file.
    file: &'a DocumentOrigin,
    /// The document as the whole file has it.
    newest: &'a DocumentRevision,
    /// The changes that the signature permits.
    policy: ModificationPolicy,
    /// The signature.
    field: &'a SignatureField,
}

/// The document as it was signed.
struct SignedRevision {
    /// The part of the file that is signed.
    bytes: SignedBytes,
    /// The objects in it.
    revision: DocumentRevision,
}

/// What the container of a signature tells.
struct ContainerFindings {
    /// Whether the signature is intact.
    integrity: Integrity,
    /// The certificate of the signer.
    signer: Option<SignerCertificate>,
    /// Whether that is trusted.
    trust: Trust,
}

impl Validation<'_> {
    /// Finds out everything about the signature.
    fn report(&self, validator: &SignatureValidator) -> SignatureReport {
        let signature = self.field.signature.as_ref().ok();
        let signed = match signature {
            Some(signature) => self.signed_revision(signature),
            None => Err(UnverifiableReason::Container.into()),
        };
        let findings = match signature {
            Some(signature) => self.examine_container(signature, signed.as_ref(), validator),
            None => ContainerFindings::unreadable(),
        };
        let mut changes = match &signed {
            Ok(signed) => self.later_changes(signed),
            Err(_) => LaterChanges::default(),
        };
        if findings.integrity != Integrity::Intact {
            // What was signed is not known, so neither is what was changed since.
            self.add_unknown_change(&mut changes);
        }
        SignatureReport {
            field: self.field.name.clone(),
            format: signature.and_then(SignatureDictionary::format),
            integrity: findings.integrity,
            signer: findings.signer,
            trust: findings.trust,
            revocation: RevocationStatus::NotChecked,
            changes,
            certification: signature.and_then(SignatureDictionary::certification),
            stated_name: signature.and_then(|signature| signature.name.clone()),
            stated_time: signature.and_then(|signature| signature.signed_at.clone()),
            reason: signature.and_then(|signature| signature.reason.clone()),
            location: signature.and_then(|signature| signature.location.clone()),
        }
    }

    /// Finds out everything about the signature, which the newest revision does not have.
    fn removal_report(&self, validator: &SignatureValidator) -> SignatureReport {
        let mut report = self.report(validator);
        let field = Some(self.field.name.as_str());
        report.changes.add(LaterChange {
            kind: ChangeKind::Signature,
            permission: self.policy.judge(ChangeKind::Signature, field),
            field: field.map(str::to_owned),
            object: Some(self.field.place.object),
        });
        report
    }

    /// Reads the document as `signature` signed it.
    ///
    /// # Errors
    /// Returns what the signature is found to be when it does not cover a whole revision.
    fn signed_revision(
        &self,
        signature: &SignatureDictionary,
    ) -> Result<SignedRevision, Integrity> {
        let file = self.file.bytes();
        let bytes = SignedBytes::read(signature, file).map_err(Integrity::from)?;
        let revision = DocumentRevision::read(self.file, bytes.end)
            .map_err(|_| Integrity::from(CoverageError::UnsignedEnd))?;
        bytes
            .check_place(file, &revision, self.field.place)
            .map_err(Integrity::from)?;
        Ok(SignedRevision { bytes, revision })
    }

    /// Checks the container of `signature` against the part of the file that is `signed`, or
    /// only reads who made it when that is not known.
    fn examine_container(
        &self,
        signature: &SignatureDictionary,
        signed: Result<&SignedRevision, &Integrity>,
        validator: &SignatureValidator,
    ) -> ContainerFindings {
        let Some(format) = signature.format() else {
            let name = signature.sub_filter.as_ref().map(PdfName::as_bytes);
            let name = String::from_utf8_lossy(name.unwrap_or(b"without a name")).into_owned();
            let unsupported = UnverifiableReason::Format(name).into();
            return ContainerFindings {
                integrity: signed.err().cloned().unwrap_or(unsupported),
                ..ContainerFindings::unreadable()
            };
        };
        let container = match SignatureContainer::parse(&signature.contents) {
            Ok(container) => container,
            Err(integrity) => {
                return ContainerFindings {
                    integrity: signed.err().cloned().unwrap_or(integrity),
                    ..ContainerFindings::unreadable()
                };
            }
        };
        let certificate = container.signer_certificate();
        let checked = match (signed, certificate) {
            (Err(integrity), _) => Err(integrity.clone()),
            (_, None) => Err(UnverifiableReason::MissingCertificate.into()),
            (Ok(signed), Some(certificate)) => {
                let ranges = signed.bytes.of(self.file.bytes());
                container
                    .verify(certificate, format, ranges)
                    .map(|()| certificate)
            }
        };
        let signer = certificate.map(SignerCertificate::new);
        match checked {
            Ok(certificate) => {
                let trusted = &validator.trusted.certificates;
                let paths = PathFinder::new(trusted, &container.certificates, validator.time);
                ContainerFindings {
                    integrity: Integrity::Intact,
                    signer,
                    trust: paths.evaluate(certificate),
                }
            }
            Err(integrity) => ContainerFindings {
                integrity,
                signer,
                trust: Trust::NotEvaluated,
            },
        }
    }

    /// The changes that were appended to the file after what is `signed`.
    fn later_changes(&self, signed: &SignedRevision) -> LaterChanges {
        let rest = self.file.bytes().get(signed.bytes.end..);
        if rest.unwrap_or_default().trim_ascii().is_empty() {
            return LaterChanges::default();
        }
        let mut changes = ChangeAnalysis::compare(
            DocumentState::from(&signed.revision),
            DocumentState::from(self.newest),
            &self.policy,
        );
        let is_readable = signed.revision.is_intact && self.newest.is_intact;
        if !is_readable || changes.changes.is_empty() {
            // Something was added, but what it does was not understood.
            self.add_unknown_change(&mut changes);
        }
        changes
    }

    /// Adds to `changes` that there can be others.
    fn add_unknown_change(&self, changes: &mut LaterChanges) {
        changes.add(LaterChange {
            kind: ChangeKind::Unknown,
            permission: self.policy.judge(ChangeKind::Unknown, None),
            field: None,
            object: None,
        });
    }
}

impl ContainerFindings {
    /// The findings when there is no container that can be read.
    fn unreadable() -> Self {
        Self {
            integrity: UnverifiableReason::Container.into(),
            signer: None,
            trust: Trust::NotEvaluated,
        }
    }
}
