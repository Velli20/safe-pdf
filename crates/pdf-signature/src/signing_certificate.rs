//! The signed attribute that names the certificate of the signer.

use const_oid::{ObjectIdentifier, db::rfc5911::ID_AA_SIGNING_CERTIFICATE_V_2};
use der::{Any, Encode, Sequence, asn1::OctetString};
use x509_cert::{Certificate, spki::AlgorithmIdentifierOwned};

use crate::{digest_algorithm::DigestAlgorithm, public_key::UnsupportedAlgorithm};

/// The attribute `signingCertificateV2` of RFC 5035.
#[derive(Debug, Clone, PartialEq, Eq, Sequence)]
pub(crate) struct SigningCertificate {
    /// The certificate of the signer, which can be followed by those of its issuers.
    certificates: Vec<CertificateDigest>,
    /// The policies it applies to.
    #[asn1(optional = "true")]
    policies: Option<Any>,
}

/// A certificate, identified by its digest.
#[derive(Debug, Clone, PartialEq, Eq, Sequence)]
struct CertificateDigest {
    /// The digest algorithm, which is SHA-256 when it is left out.
    #[asn1(optional = "true")]
    algorithm: Option<AlgorithmIdentifierOwned>,
    /// The digest of the certificate.
    digest: OctetString,
    /// The issuer and serial number.
    #[asn1(optional = "true")]
    issuer_and_serial_number: Option<Any>,
}

impl SigningCertificate {
    /// The type of the attribute.
    pub(crate) const TYPE: ObjectIdentifier = ID_AA_SIGNING_CERTIFICATE_V_2;

    /// Names `certificate`.
    pub(crate) fn new(certificate: &Certificate) -> der::Result<Self> {
        let digest = DigestAlgorithm::Sha256.digest(&[&certificate.to_der()?]);
        Ok(Self {
            certificates: vec![CertificateDigest {
                algorithm: None,
                digest: OctetString::new(digest)?,
                issuer_and_serial_number: None,
            }],
            policies: None,
        })
    }

    /// Whether this names `certificate` as that of the signer.
    ///
    /// # Errors
    /// Fails when the digest is not supported.
    pub(crate) fn names(&self, certificate: &Certificate) -> Result<bool, UnsupportedAlgorithm> {
        let Some(named) = self.certificates.first() else {
            return Ok(false);
        };
        let algorithm = match &named.algorithm {
            Some(algorithm) => DigestAlgorithm::try_from(algorithm.oid)?,
            None => DigestAlgorithm::Sha256,
        };
        let Ok(certificate) = certificate.to_der() else {
            return Ok(false);
        };
        Ok(algorithm.digest(&[&certificate]) == named.digest.as_bytes())
    }
}
