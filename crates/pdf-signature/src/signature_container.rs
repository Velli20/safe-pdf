//! The CMS container that holds a signature.

use cms::{
    cert::CertificateChoices,
    content_info::ContentInfo,
    signed_data::{SignedAttributes, SignedData, SignerIdentifier, SignerInfo},
};
use const_oid::{
    ObjectIdentifier,
    db::rfc5911::{ID_CONTENT_TYPE, ID_DATA, ID_MESSAGE_DIGEST, ID_SIGNED_DATA},
};
use der::{Decode, Encode, Reader, SliceReader, asn1::OctetString};
use x509_cert::{Certificate, ext::pkix::SubjectKeyIdentifier};

use crate::{
    digest_algorithm::DigestAlgorithm,
    public_key::{PublicKey, SignatureAlgorithm, UnsupportedAlgorithm, VerificationError},
    signature_format::SignatureFormat,
    signature_report::{Integrity, IntegrityFailure, UnverifiableReason},
    signed_bytes::CoverageError,
    signing_certificate::SigningCertificate,
};

impl From<IntegrityFailure> for Integrity {
    fn from(failure: IntegrityFailure) -> Self {
        Self::Broken(failure)
    }
}

impl From<CoverageError> for Integrity {
    fn from(error: CoverageError) -> Self {
        Self::Broken(error.into())
    }
}

impl From<UnverifiableReason> for Integrity {
    fn from(reason: UnverifiableReason) -> Self {
        Self::Unverifiable(reason)
    }
}

impl From<UnsupportedAlgorithm> for Integrity {
    fn from(UnsupportedAlgorithm(description): UnsupportedAlgorithm) -> Self {
        Self::Unverifiable(UnverifiableReason::Algorithm(description))
    }
}

impl From<VerificationError> for Integrity {
    fn from(error: VerificationError) -> Self {
        match error {
            VerificationError::Unsupported(algorithm) => algorithm.into(),
            VerificationError::Mismatch => IntegrityFailure::SignatureMismatch.into(),
        }
    }
}

/// A container with the signature of one signer.
pub(crate) struct SignatureContainer {
    /// The signature.
    signer: SignerInfo,
    /// The certificates in the container, in no particular order.
    pub(crate) certificates: Vec<Certificate>,
}

impl SignatureContainer {
    /// Reads the container at the start of `contents`, which zeros can follow.
    ///
    /// # Errors
    /// Returns what the signature is found to be when there is no such container.
    pub(crate) fn parse(contents: &[u8]) -> Result<Self, Integrity> {
        let unreadable = |_| Integrity::from(UnverifiableReason::Container);
        let mut reader = SliceReader::new(contents).map_err(unreadable)?;
        let container = ContentInfo::decode(&mut reader).map_err(unreadable)?;
        let padding = reader
            .read_slice(reader.remaining_len())
            .map_err(unreadable)?;
        if padding.iter().any(|byte| *byte != 0) {
            return Err(IntegrityFailure::UnsignedData.into());
        }
        if container.content_type != ID_SIGNED_DATA {
            return Err(UnverifiableReason::Container.into());
        }
        let data: SignedData = container.content.decode_as().map_err(unreadable)?;
        let content = &data.encap_content_info;
        if content.econtent_type != ID_DATA || content.econtent.is_some() {
            return Err(UnverifiableReason::Format("with enclosed content".to_owned()).into());
        }
        let mut signers = data.signer_infos.0.into_vec().into_iter();
        let (Some(signer), None) = (signers.next(), signers.next()) else {
            return Err(UnverifiableReason::Container.into());
        };
        let certificates = data.certificates.map(|set| set.0.into_vec());
        Ok(Self {
            signer,
            certificates: certificates
                .into_iter()
                .flatten()
                .filter_map(|choice| match choice {
                    CertificateChoices::Certificate(certificate) => Some(certificate),
                    CertificateChoices::Other(_) => None,
                })
                .collect(),
        })
    }

    /// The certificate that the signature names as that of the signer.
    pub(crate) fn signer_certificate(&self) -> Option<&Certificate> {
        self.certificates.iter().find(|certificate| {
            let content = &certificate.tbs_certificate;
            match &self.signer.sid {
                SignerIdentifier::IssuerAndSerialNumber(named) => {
                    content.issuer == named.issuer && content.serial_number == named.serial_number
                }
                SignerIdentifier::SubjectKeyIdentifier(named) => content
                    .get::<SubjectKeyIdentifier>()
                    .is_ok_and(|key| key.is_some_and(|(_, key)| key == *named)),
            }
        })
    }

    /// Checks that the owner of `certificate` signed `signed_ranges` in the format `format`.
    ///
    /// # Errors
    /// Returns what the signature is found to be when that is not so, or cannot be told.
    pub(crate) fn verify(
        &self,
        certificate: &Certificate,
        format: SignatureFormat,
        signed_ranges: [&[u8]; 2],
    ) -> Result<(), Integrity> {
        let digest = DigestAlgorithm::try_from(self.signer.digest_alg.oid)?;
        let algorithm = SignatureAlgorithm::try_from(&self.signer.signature_algorithm)?;
        if algorithm.digest.is_some_and(|stated| stated != digest) {
            let mixed = "a signature with two digest algorithms".to_owned();
            return Err(UnsupportedAlgorithm(mixed).into());
        }
        let key = PublicKey::try_from(&certificate.tbs_certificate.subject_public_key_info)?;
        let content_hash = digest.digest(&signed_ranges);
        let attributes = self.signer.signed_attrs.as_ref();
        let hash = match attributes {
            Some(attributes) => {
                let encoded = attributes
                    .to_der()
                    .map_err(|_| UnverifiableReason::Container)?;
                digest.digest(&[&encoded])
            }
            None if format == SignatureFormat::Pkcs7Detached => content_hash.clone(),
            None => return Err(IntegrityFailure::Attributes.into()),
        };
        // The digest comes first: when it differs, the document is what changed.
        if let Some(attributes) = attributes {
            AttributeCheck(attributes).check(&content_hash, certificate)?;
        }
        let signature = self.signer.signature.as_bytes();
        Ok(key.verify(algorithm.scheme, digest, &hash, signature)?)
    }
}

/// Checks the attributes that are signed along with the content.
struct AttributeCheck<'a>(&'a SignedAttributes);

impl AttributeCheck<'_> {
    /// Checks that the attributes are about content with the digest `content_hash`, signed by
    /// the owner of `certificate`.
    fn check(&self, content_hash: &[u8], certificate: &Certificate) -> Result<(), Integrity> {
        let content_type = self.value::<ObjectIdentifier>(ID_CONTENT_TYPE)?;
        let stated_hash = self.value::<OctetString>(ID_MESSAGE_DIGEST)?;
        let (Some(ID_DATA), Some(stated_hash)) = (content_type, stated_hash) else {
            return Err(IntegrityFailure::Attributes.into());
        };
        if stated_hash.as_bytes() != content_hash {
            return Err(IntegrityFailure::ContentChanged.into());
        }
        let Some(signer) = self.value::<SigningCertificate>(SigningCertificate::TYPE)? else {
            return Ok(());
        };
        if signer.names(certificate)? {
            Ok(())
        } else {
            Err(IntegrityFailure::Attributes.into())
        }
    }

    /// The value of the attribute `kind`, or `None` when there is no such attribute.
    fn value<T: for<'a> der::Choice<'a> + for<'a> der::DecodeValue<'a>>(
        &self,
        kind: ObjectIdentifier,
    ) -> Result<Option<T>, Integrity> {
        let Self(attributes) = self;
        let mut found = attributes.iter().filter(|attribute| attribute.oid == kind);
        let Some(attribute) = found.next() else {
            return Ok(None);
        };
        let mut values = attribute.values.iter();
        let (Some(value), None, None) = (values.next(), values.next(), found.next()) else {
            return Err(IntegrityFailure::Attributes.into());
        };
        value
            .decode_as()
            .map(Some)
            .map_err(|_| IntegrityFailure::Attributes.into())
    }
}
