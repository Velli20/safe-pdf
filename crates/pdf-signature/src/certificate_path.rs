//! Chains of certificates from a signer to a trusted one.

use std::time::Duration;

use const_oid::{
    AssociatedOid, ObjectIdentifier,
    db::rfc5280::{
        ANY_EXTENDED_KEY_USAGE, ID_CE_AUTHORITY_KEY_IDENTIFIER, ID_CE_BASIC_CONSTRAINTS,
        ID_CE_CERTIFICATE_POLICIES, ID_CE_CRL_DISTRIBUTION_POINTS, ID_CE_EXT_KEY_USAGE,
        ID_CE_KEY_USAGE, ID_CE_NAME_CONSTRAINTS, ID_CE_SUBJECT_ALT_NAME,
        ID_CE_SUBJECT_KEY_IDENTIFIER, ID_KP_EMAIL_PROTECTION,
    },
};
use der::{Decode, Encode};
use x509_cert::{
    Certificate,
    ext::pkix::{BasicConstraints, ExtendedKeyUsage, KeyUsage},
};

use crate::{
    digest_algorithm::DigestAlgorithm,
    public_key::{PublicKey, SignatureAlgorithm, VerificationError},
    signature_report::{Trust, UntrustedReason},
};

/// The most certificates in a chain.
const LONGEST_PATH: usize = 8;

/// The most signatures to check for one signer. The document determines which certificates there
/// are, so it could otherwise keep this busy.
const MOST_CHECKS: usize = 32;

/// The critical extensions that are respected, or do not matter for signatures.
const KNOWN_EXTENSIONS: [ObjectIdentifier; 8] = [
    ID_CE_AUTHORITY_KEY_IDENTIFIER,
    ID_CE_BASIC_CONSTRAINTS,
    ID_CE_CERTIFICATE_POLICIES,
    ID_CE_CRL_DISTRIBUTION_POINTS,
    ID_CE_EXT_KEY_USAGE,
    ID_CE_KEY_USAGE,
    ID_CE_SUBJECT_ALT_NAME,
    ID_CE_SUBJECT_KEY_IDENTIFIER,
];

/// The uses of a certificate that include signing documents: any, documents (RFC 9336, and the
/// ones of two vendors) and email.
const SIGNING_USES: [ObjectIdentifier; 5] = [
    ANY_EXTENDED_KEY_USAGE,
    ObjectIdentifier::new_unwrap("1.3.6.1.5.5.7.3.36"),
    ObjectIdentifier::new_unwrap("1.2.840.113583.1.1.5"),
    ObjectIdentifier::new_unwrap("1.3.6.1.4.1.311.10.3.12"),
    ID_KP_EMAIL_PROTECTION,
];

/// Looks for chains of certificates.
pub(crate) struct PathFinder<'a> {
    /// The certificates that the caller trusts.
    trusted: &'a [Certificate],
    /// Other certificates, which are not trusted by themselves.
    known: &'a [Certificate],
    /// The time at which all have to be valid, since 1970.
    time: Duration,
    /// How many more signatures can be checked.
    checks_left: usize,
}

impl<'a> PathFinder<'a> {
    /// Looks for chains to one of `trusted`, which can lead over `known`, at `time`.
    pub(crate) fn new(
        trusted: &'a [Certificate],
        known: &'a [Certificate],
        time: Duration,
    ) -> Self {
        Self {
            trusted,
            known,
            time,
            checks_left: MOST_CHECKS,
        }
    }

    /// Whether `signer` leads to a trusted certificate.
    pub(crate) fn evaluate(mut self, signer: &Certificate) -> Trust {
        if let Some(problem) = SignerUse(signer).problem() {
            return problem;
        }
        if self.trusted.contains(signer) {
            return self.judge(&[signer]);
        }
        self.extend(&[signer])
    }

    /// Looks for a chain that begins with `path`. Returns the best that was found.
    fn extend(&mut self, path: &[&Certificate]) -> Trust {
        let mut best = Trust::Untrusted(UntrustedReason::UnknownIssuer);
        let Some(last) = path.last() else {
            return best;
        };
        if path.len() >= LONGEST_PATH {
            return Trust::Undetermined("a long chain of certificates".to_owned());
        }
        let trusted = self.trusted.iter().map(|issuer| Candidate {
            certificate: issuer,
            is_trusted: true,
        });
        let known = self.known.iter().map(|issuer| Candidate {
            certificate: issuer,
            is_trusted: false,
        });
        for candidate in trusted.chain(known) {
            let issuer = candidate.certificate;
            let is_issuer = issuer.tbs_certificate.subject == last.tbs_certificate.issuer;
            if !is_issuer || path.contains(&issuer) {
                continue;
            }
            let Some(checks_left) = self.checks_left.checked_sub(1) else {
                return Trust::Undetermined("a large number of certificates".to_owned());
            };
            self.checks_left = checks_left;
            let link = CertificateLink {
                issuer,
                subject: last,
                certificates_below: path.len().saturating_sub(1),
            };
            let longer = [path, &[issuer]].concat();
            let found = match link.problem() {
                Some(problem) if candidate.is_trusted => problem,
                // Anyone can put a certificate with the right name into the document.
                Some(problem @ Trust::Undetermined(_)) => problem,
                Some(_) => continue,
                None if candidate.is_trusted => self.judge(&longer),
                None => self.extend(&longer),
            };
            if matches!(found, Trust::Trusted { .. }) {
                return found;
            }
            best = found.better(best);
        }
        best
    }

    /// Judges the complete chain `path`, whose signatures are right.
    fn judge(&self, path: &[&Certificate]) -> Trust {
        for certificate in path {
            let content = &certificate.tbs_certificate;
            for extension in content.extensions.iter().flatten() {
                let is_unsupported = extension.extn_id == ID_CE_NAME_CONSTRAINTS
                    || (extension.critical && !KNOWN_EXTENSIONS.contains(&extension.extn_id));
                if is_unsupported {
                    let extension = extension.extn_id;
                    return Trust::Undetermined(format!("the certificate extension {extension}"));
                }
            }
            let validity = &content.validity;
            if self.time < validity.not_before.to_unix_duration()
                || self.time > validity.not_after.to_unix_duration()
            {
                return Trust::Untrusted(UntrustedReason::OutsideValidity);
            }
        }
        match path.last() {
            Some(anchor) => Trust::Trusted {
                anchor: anchor.tbs_certificate.subject.to_string(),
            },
            None => Trust::Untrusted(UntrustedReason::UnknownIssuer),
        }
    }
}

impl Trust {
    /// The one that tells more, when neither is [`Trust::Trusted`].
    fn better(self, other: Self) -> Self {
        match (&self, &other) {
            (Self::Untrusted(this), Self::Untrusted(that)) if this < that => other,
            (Self::Untrusted(_), Self::Undetermined(_)) => other,
            _ => self,
        }
    }
}

/// A certificate that may have issued another one.
struct Candidate<'a> {
    /// The certificate.
    certificate: &'a Certificate,
    /// Whether the caller trusts it.
    is_trusted: bool,
}

/// An extension of a certificate, if it has it.
struct Extension<'a>(&'a Certificate);

impl<'a> Extension<'a> {
    /// Reads the extension of the type `T`.
    fn read<T: Decode<'a> + AssociatedOid>(self) -> der::Result<Option<T>> {
        let extension = self.0.tbs_certificate.get::<T>()?;
        Ok(extension.map(|(_, extension)| extension))
    }
}

/// What a signer uses their certificate for.
struct SignerUse<'a>(&'a Certificate);

impl SignerUse<'_> {
    /// Why the certificate is not for signing documents, if that is so.
    fn problem(&self) -> Option<Trust> {
        let Self(certificate) = self;
        let usage = Extension(certificate).read::<KeyUsage>();
        let purposes = Extension(certificate).read::<ExtendedKeyUsage>();
        let (Ok(usage), Ok(purposes)) = (usage, purposes) else {
            return Some(Trust::Untrusted(UntrustedReason::InvalidChain));
        };
        let can_sign =
            usage.is_none_or(|usage| usage.digital_signature() || usage.non_repudiation());
        let is_for_documents = purposes.is_none_or(|purposes| {
            let mut purposes = purposes.0.iter();
            purposes.any(|purpose| SIGNING_USES.contains(purpose))
        });
        if can_sign && is_for_documents {
            return None;
        }
        Some(Trust::Untrusted(UntrustedReason::NotForSigning))
    }
}

/// A certificate and the one that it says issued it.
struct CertificateLink<'a> {
    /// The issuer.
    issuer: &'a Certificate,
    /// The issued certificate.
    subject: &'a Certificate,
    /// The number of issuers below this one.
    certificates_below: usize,
}

impl CertificateLink<'_> {
    /// Why the issuer did not issue the certificate or must not have, if that is so.
    fn problem(&self) -> Option<Trust> {
        let invalid = Some(Trust::Untrusted(UntrustedReason::InvalidChain));
        if !self.may_issue() {
            return invalid;
        }
        match self.verify() {
            Ok(()) => None,
            Err(VerificationError::Mismatch) => invalid,
            Err(VerificationError::Unsupported(algorithm)) => {
                Some(Trust::Undetermined(algorithm.0))
            }
        }
    }

    /// Whether the issuer may issue certificates, with as many below it.
    fn may_issue(&self) -> bool {
        let constraints = Extension(self.issuer).read::<BasicConstraints>();
        let usage = Extension(self.issuer).read::<KeyUsage>();
        let (Ok(Some(constraints)), Ok(usage)) = (constraints, usage) else {
            return false;
        };
        let longest = constraints.path_len_constraint.map(usize::from);
        constraints.ca
            && longest.is_none_or(|longest| self.certificates_below <= longest)
            && usage.is_none_or(|usage| usage.key_cert_sign())
    }

    /// Checks the signature of the issuer.
    fn verify(&self) -> Result<(), VerificationError> {
        let Certificate {
            tbs_certificate: content,
            signature_algorithm,
            signature,
        } = self.subject;
        if content.signature != *signature_algorithm {
            return Err(VerificationError::Mismatch);
        }
        let algorithm = SignatureAlgorithm::try_from(signature_algorithm)?;
        let digest = algorithm.digest.ok_or(signature_algorithm.oid);
        let digest: DigestAlgorithm =
            digest.map_err(crate::public_key::UnsupportedAlgorithm::from)?;
        let key = PublicKey::try_from(&self.issuer.tbs_certificate.subject_public_key_info)?;
        let mismatch = VerificationError::Mismatch;
        let encoded = content.to_der().map_err(|_| mismatch.clone())?;
        let signature = signature.as_bytes().ok_or(mismatch)?;
        key.verify(
            algorithm.scheme,
            digest,
            &digest.digest(&[&encoded]),
            signature,
        )
    }
}
