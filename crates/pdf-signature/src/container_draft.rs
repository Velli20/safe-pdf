//! Containers of new signatures.

use cms::{
    cert::{CertificateChoices, IssuerAndSerialNumber},
    content_info::{CmsVersion, ContentInfo},
    signed_data::{
        CertificateSet, EncapsulatedContentInfo, SignedAttributes, SignedData, SignerIdentifier,
        SignerInfo, SignerInfos,
    },
};
use const_oid::{
    ObjectIdentifier,
    db::{
        rfc5911::{ID_CONTENT_TYPE, ID_DATA, ID_MESSAGE_DIGEST, ID_SIGNED_DATA},
        rfc5912::{ECDSA_WITH_SHA_256, ECDSA_WITH_SHA_384, SHA_256_WITH_RSA_ENCRYPTION},
    },
};
use der::{
    Any, Encode, EncodeValue, Tagged,
    asn1::{Null, OctetString, SetOfVec},
};
use thiserror::Error;
use x509_cert::{Certificate, attr::Attribute, spki::AlgorithmIdentifierOwned};

use crate::{
    certificate_list::CertificateList,
    digest_algorithm::DigestAlgorithm,
    public_key::{PublicKey, SignatureScheme, UnsupportedAlgorithm},
    signing_certificate::SigningCertificate,
};

/// Room for everything in a container other than the certificates and the signature.
const CONTAINER_OVERHEAD: usize = 1024;

/// A signature could not be made.
#[derive(Debug, Error)]
pub enum SigningError {
    /// No certificate was given.
    #[error("the certificate of the signer is missing")]
    MissingCertificate,
    /// The key of the certificate, described here, cannot be used.
    #[error("{0} is not supported")]
    UnsupportedKey(String),
    /// The signature was not made with the key of the certificate for the bytes to sign.
    #[error("the signature does not match the certificate")]
    SignatureMismatch,
    /// The container could not be encoded.
    #[error("the signature cannot be encoded: {0}")]
    Encoding(#[from] der::Error),
}

impl From<UnsupportedAlgorithm> for SigningError {
    fn from(UnsupportedAlgorithm(description): UnsupportedAlgorithm) -> Self {
        Self::UnsupportedKey(description)
    }
}

/// How the host has to sign. The key of the certificate decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SigningAlgorithm {
    /// RSA with the padding of PKCS #1 v1.5, and SHA-256.
    RsaSha256,
    /// ECDSA on the curve P-256, with SHA-256.
    EcdsaP256Sha256,
    /// ECDSA on the curve P-384, with SHA-384.
    EcdsaP384Sha384,
}

impl SigningAlgorithm {
    /// The digest that is signed.
    fn digest(self) -> DigestAlgorithm {
        match self {
            Self::RsaSha256 | Self::EcdsaP256Sha256 => DigestAlgorithm::Sha256,
            Self::EcdsaP384Sha384 => DigestAlgorithm::Sha384,
        }
    }

    /// How the signature is made from the digest.
    fn scheme(self) -> SignatureScheme {
        match self {
            Self::RsaSha256 => SignatureScheme::RsaPkcs1,
            Self::EcdsaP256Sha256 | Self::EcdsaP384Sha384 => SignatureScheme::Ecdsa,
        }
    }

    /// The identifier that containers name it by.
    fn identifier(self) -> AlgorithmIdentifierOwned {
        let (oid, parameters) = match self {
            Self::RsaSha256 => (SHA_256_WITH_RSA_ENCRYPTION, Some(Any::from(Null))),
            Self::EcdsaP256Sha256 => (ECDSA_WITH_SHA_256, None),
            Self::EcdsaP384Sha384 => (ECDSA_WITH_SHA_384, None),
        };
        AlgorithmIdentifierOwned { oid, parameters }
    }
}

/// Who signs: a certificate, whose private key only the host has.
#[derive(Debug, Clone)]
pub struct SigningIdentity {
    /// The certificate of the signer.
    signer: Certificate,
    /// The certificates that lead from it to a trusted one.
    issuers: Vec<Certificate>,
    /// The key of the signer.
    key: PublicKey,
    /// How the key is used.
    algorithm: SigningAlgorithm,
}

impl SigningIdentity {
    /// Signs with the first of `certificates`. The others, which are those of its issuers, are
    /// included in signatures.
    ///
    /// # Errors
    /// Fails when there is none, or its key is not supported.
    pub fn new(certificates: CertificateList) -> Result<Self, SigningError> {
        let mut certificates = certificates.certificates.into_iter();
        let signer = certificates
            .next()
            .ok_or(SigningError::MissingCertificate)?;
        let key = PublicKey::try_from(&signer.tbs_certificate.subject_public_key_info)?;
        let mut issuers = Vec::new();
        for issuer in certificates {
            if issuer != signer && !issuers.contains(&issuer) {
                issuers.push(issuer);
            }
        }
        Ok(Self {
            algorithm: match key {
                PublicKey::Rsa(_) => SigningAlgorithm::RsaSha256,
                PublicKey::P256(_) => SigningAlgorithm::EcdsaP256Sha256,
                PublicKey::P384(_) => SigningAlgorithm::EcdsaP384Sha384,
            },
            signer,
            issuers,
            key,
        })
    }

    /// How the host has to sign.
    #[must_use]
    pub fn algorithm(&self) -> SigningAlgorithm {
        self.algorithm
    }

    /// The most bytes that a container takes.
    ///
    /// # Errors
    /// Fails when a certificate cannot be encoded.
    pub fn max_container_len(&self) -> Result<usize, SigningError> {
        let signature_len = match &self.key {
            PublicKey::Rsa(key) => rsa::traits::PublicKeyParts::size(key.as_ref()),
            PublicKey::P256(_) | PublicKey::P384(_) => 128,
        };
        let mut length = CONTAINER_OVERHEAD.saturating_add(signature_len);
        // The signer is also named by its issuer and serial number.
        for certificate in self.issuers.iter().chain([&self.signer, &self.signer]) {
            length = length.saturating_add(certificate.to_der()?.len());
        }
        Ok(length)
    }

    /// Prepares the container of a signature over `signed_ranges`, one after the other.
    ///
    /// # Errors
    /// Fails when it cannot be encoded.
    pub fn draft(self, signed_ranges: [&[u8]; 2]) -> Result<ContainerDraft, SigningError> {
        let hash = self.algorithm.digest().digest(&signed_ranges);
        let attributes = [
            SignedAttribute::new(ID_CONTENT_TYPE, &ID_DATA)?,
            SignedAttribute::new(ID_MESSAGE_DIGEST, &OctetString::new(hash)?)?,
            SignedAttribute::new(
                SigningCertificate::TYPE,
                &SigningCertificate::new(&self.signer)?,
            )?,
        ];
        let attributes = attributes.into_iter().map(|SignedAttribute(value)| value);
        let attributes = SetOfVec::try_from(attributes.collect::<Vec<_>>())?;
        Ok(ContainerDraft {
            encoded_attributes: attributes.to_der()?,
            attributes,
            identity: self,
        })
    }
}

/// An attribute that is signed.
struct SignedAttribute(Attribute);

impl SignedAttribute {
    /// The attribute `kind` with one value.
    fn new(kind: ObjectIdentifier, value: &(impl Tagged + EncodeValue)) -> der::Result<Self> {
        let mut values = SetOfVec::new();
        values.insert(Any::encode_from(value)?)?;
        Ok(Self(Attribute { oid: kind, values }))
    }
}

/// The container of a signature that the host still has to make.
#[derive(Debug, Clone)]
pub struct ContainerDraft {
    /// Who signs.
    identity: SigningIdentity,
    /// The signed attributes, which include the digest of the document.
    attributes: SignedAttributes,
    /// Their encoding.
    encoded_attributes: Vec<u8>,
}

impl ContainerDraft {
    /// The bytes that the host signs with [`Self::algorithm`]. They are not a digest: the
    /// algorithm includes computing it.
    #[must_use]
    pub fn bytes_to_sign(&self) -> &[u8] {
        &self.encoded_attributes
    }

    /// How the host has to sign.
    #[must_use]
    pub fn algorithm(&self) -> SigningAlgorithm {
        self.identity.algorithm
    }

    /// Completes the container with the `signature` of [`Self::bytes_to_sign`], and returns it
    /// in DER format. An ECDSA signature can be in DER format or, as browsers return it, two
    /// numbers of fixed length.
    ///
    /// # Errors
    /// Fails when the signature was not made with the key of the certificate for these bytes.
    pub fn finish(self, signature: &[u8]) -> Result<Vec<u8>, SigningError> {
        let signature = self.confirmed_signature(signature)?;
        let digest_algorithm = AlgorithmIdentifierOwned {
            oid: self.identity.algorithm.digest().identifier(),
            parameters: None,
        };
        let SigningIdentity {
            signer,
            issuers,
            algorithm,
            ..
        } = self.identity;
        let content = &signer.tbs_certificate;
        let signature = SignerInfo {
            version: CmsVersion::V1,
            sid: SignerIdentifier::IssuerAndSerialNumber(IssuerAndSerialNumber {
                issuer: content.issuer.clone(),
                serial_number: content.serial_number.clone(),
            }),
            digest_alg: digest_algorithm.clone(),
            signed_attrs: Some(self.attributes),
            signature_algorithm: algorithm.identifier(),
            signature: OctetString::new(signature)?,
            unsigned_attrs: None,
        };
        let certificates = issuers.into_iter().chain([signer]);
        let certificates: Vec<_> = certificates.map(CertificateChoices::Certificate).collect();
        let data = SignedData {
            version: CmsVersion::V1,
            digest_algorithms: SetOfVec::try_from(vec![digest_algorithm])?,
            encap_content_info: EncapsulatedContentInfo {
                econtent_type: ID_DATA,
                econtent: None,
            },
            certificates: Some(CertificateSet(SetOfVec::try_from(certificates)?)),
            crls: None,
            signer_infos: SignerInfos(SetOfVec::try_from(vec![signature])?),
        };
        let container = ContentInfo {
            content_type: ID_SIGNED_DATA,
            content: Any::encode_from(&data)?,
        };
        Ok(container.to_der()?)
    }

    /// The `signature` as containers hold it, once it is known to be right.
    fn confirmed_signature(&self, signature: &[u8]) -> Result<Vec<u8>, SigningError> {
        let SigningIdentity { key, algorithm, .. } = &self.identity;
        let digest = algorithm.digest();
        let hash = digest.digest(&[&self.encoded_attributes]);
        let is_right = |signature: &[u8]| {
            key.verify(algorithm.scheme(), digest, &hash, signature)
                .is_ok()
        };
        if is_right(signature) {
            return Ok(signature.to_vec());
        }
        key.encode_fixed_signature(signature)
            .filter(|signature| is_right(signature))
            .ok_or(SigningError::SignatureMismatch)
    }
}
