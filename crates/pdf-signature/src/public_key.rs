//! Checks of raw signatures with public keys.

use const_oid::{
    ObjectIdentifier,
    db::{
        DB,
        rfc5912::{
            ECDSA_WITH_SHA_256, ECDSA_WITH_SHA_384, ECDSA_WITH_SHA_512, ID_EC_PUBLIC_KEY, ID_MGF_1,
            ID_RSASSA_PSS, RSA_ENCRYPTION, SECP_256_R_1, SECP_384_R_1, SHA_256_WITH_RSA_ENCRYPTION,
            SHA_384_WITH_RSA_ENCRYPTION, SHA_512_WITH_RSA_ENCRYPTION,
        },
    },
};
use der::{Decode, asn1::ObjectIdentifier as Oid};
use p256::ecdsa::signature::hazmat::PrehashVerifier;
use rsa::{
    BigUint, Pkcs1v15Sign, Pss, RsaPublicKey,
    pkcs1::{self, RsaPssParams},
    traits::PublicKeyParts,
};
use sha2::{Sha256, Sha384, Sha512};
use thiserror::Error;
use x509_cert::spki::{AlgorithmIdentifierOwned, SubjectPublicKeyInfoOwned};

use crate::digest_algorithm::DigestAlgorithm;

/// The shortest RSA key that is considered secure, in bytes.
const SHORTEST_RSA_KEY: usize = 256;

/// The longest RSA key that is used, in bits. Longer ones take too much time.
const LONGEST_RSA_KEY: usize = 8192;

/// An algorithm, or a use of one, that is not supported.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0} is not supported")]
pub(crate) struct UnsupportedAlgorithm(pub(crate) String);

impl From<ObjectIdentifier> for UnsupportedAlgorithm {
    /// Names the algorithm, or gives its identifier when the name is not known.
    fn from(algorithm: ObjectIdentifier) -> Self {
        let name = DB.by_oid(&algorithm).map(str::to_owned);
        Self(name.unwrap_or_else(|| algorithm.to_string()))
    }
}

/// How a signature is made from a digest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SignatureScheme {
    /// RSA with the padding of PKCS #1 v1.5.
    RsaPkcs1,
    /// RSA-PSS with a salt of `salt_len` bytes.
    RsaPss { salt_len: usize },
    /// ECDSA.
    Ecdsa,
}

/// A supported signature algorithm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SignatureAlgorithm {
    /// How the signature is made.
    pub(crate) scheme: SignatureScheme,
    /// The digest that is signed; `None` when it is stated elsewhere.
    pub(crate) digest: Option<DigestAlgorithm>,
}

impl TryFrom<&AlgorithmIdentifierOwned> for SignatureAlgorithm {
    type Error = UnsupportedAlgorithm;

    fn try_from(algorithm: &AlgorithmIdentifierOwned) -> Result<Self, Self::Error> {
        let (scheme, digest) = match algorithm.oid {
            RSA_ENCRYPTION => (SignatureScheme::RsaPkcs1, None),
            SHA_256_WITH_RSA_ENCRYPTION => {
                (SignatureScheme::RsaPkcs1, Some(DigestAlgorithm::Sha256))
            }
            SHA_384_WITH_RSA_ENCRYPTION => {
                (SignatureScheme::RsaPkcs1, Some(DigestAlgorithm::Sha384))
            }
            SHA_512_WITH_RSA_ENCRYPTION => {
                (SignatureScheme::RsaPkcs1, Some(DigestAlgorithm::Sha512))
            }
            ECDSA_WITH_SHA_256 => (SignatureScheme::Ecdsa, Some(DigestAlgorithm::Sha256)),
            ECDSA_WITH_SHA_384 => (SignatureScheme::Ecdsa, Some(DigestAlgorithm::Sha384)),
            ECDSA_WITH_SHA_512 => (SignatureScheme::Ecdsa, Some(DigestAlgorithm::Sha512)),
            ID_RSASSA_PSS => return Self::pss(algorithm),
            other => return Err(other.into()),
        };
        Ok(Self { scheme, digest })
    }
}

impl SignatureAlgorithm {
    /// Reads the parameters of RSA-PSS.
    fn pss(algorithm: &AlgorithmIdentifierOwned) -> Result<Self, UnsupportedAlgorithm> {
        let parameters = algorithm.parameters.as_ref();
        let parameters = parameters.and_then(|value| value.decode_as::<RsaPssParams<'_>>().ok());
        let Some(parameters) = parameters else {
            // Without parameters it uses SHA-1.
            return Err(algorithm.oid.into());
        };
        let digest = DigestAlgorithm::try_from(parameters.hash.oid)?;
        let mask = parameters.mask_gen;
        let mask_digest = mask.parameters.map(|digest| digest.oid);
        if mask.oid != ID_MGF_1 || mask_digest != Some(digest.identifier()) {
            return Err(mask.oid.into());
        }
        Ok(Self {
            scheme: SignatureScheme::RsaPss {
                salt_len: parameters.salt_len.into(),
            },
            digest: Some(digest),
        })
    }
}

/// Why a signature was not confirmed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub(crate) enum VerificationError {
    /// It cannot be checked.
    #[error(transparent)]
    Unsupported(#[from] UnsupportedAlgorithm),
    /// It was not made with the key for these data.
    #[error("the signature does not match")]
    Mismatch,
}

/// A public key of a supported kind.
#[derive(Debug, Clone)]
pub(crate) enum PublicKey {
    Rsa(Box<RsaPublicKey>),
    P256(Box<p256::ecdsa::VerifyingKey>),
    P384(Box<p384::ecdsa::VerifyingKey>),
}

impl TryFrom<&SubjectPublicKeyInfoOwned> for PublicKey {
    type Error = UnsupportedAlgorithm;

    fn try_from(info: &SubjectPublicKeyInfoOwned) -> Result<Self, Self::Error> {
        let damaged = || UnsupportedAlgorithm("a damaged public key".to_owned());
        let key = info.subject_public_key.as_bytes().ok_or_else(damaged)?;
        match info.algorithm.oid {
            RSA_ENCRYPTION => {
                let key = pkcs1::RsaPublicKey::from_der(key).map_err(|_| damaged())?;
                let modulus = BigUint::from_bytes_be(key.modulus.as_bytes());
                let exponent = BigUint::from_bytes_be(key.public_exponent.as_bytes());
                let key = RsaPublicKey::new_with_max_size(modulus, exponent, LONGEST_RSA_KEY)
                    .map_err(|_| UnsupportedAlgorithm("this RSA key".to_owned()))?;
                if key.size() < SHORTEST_RSA_KEY {
                    let bits = key.size().saturating_mul(8);
                    return Err(UnsupportedAlgorithm(format!("an RSA key of {bits} bits")));
                }
                Ok(Self::Rsa(Box::new(key)))
            }
            ID_EC_PUBLIC_KEY => {
                let curve = info.algorithm.parameters.as_ref();
                let curve = curve.and_then(|curve| curve.decode_as::<Oid>().ok());
                match curve {
                    Some(SECP_256_R_1) => p256::ecdsa::VerifyingKey::from_sec1_bytes(key)
                        .map(|key| Self::P256(Box::new(key)))
                        .map_err(|_| damaged()),
                    Some(SECP_384_R_1) => p384::ecdsa::VerifyingKey::from_sec1_bytes(key)
                        .map(|key| Self::P384(Box::new(key)))
                        .map_err(|_| damaged()),
                    Some(other) => Err(other.into()),
                    None => Err(info.algorithm.oid.into()),
                }
            }
            other => Err(other.into()),
        }
    }
}

impl PublicKey {
    /// Checks that `signature` was made with this key and `scheme` for the digest `hash`, which
    /// `digest` computed.
    ///
    /// # Errors
    /// Fails when it was not, or the key is for another scheme.
    pub(crate) fn verify(
        &self,
        scheme: SignatureScheme,
        digest: DigestAlgorithm,
        hash: &[u8],
        signature: &[u8],
    ) -> Result<(), VerificationError> {
        let is_match = match (self, scheme) {
            (Self::Rsa(key), SignatureScheme::RsaPkcs1) => {
                let padding = match digest {
                    DigestAlgorithm::Sha256 => Pkcs1v15Sign::new::<Sha256>(),
                    DigestAlgorithm::Sha384 => Pkcs1v15Sign::new::<Sha384>(),
                    DigestAlgorithm::Sha512 => Pkcs1v15Sign::new::<Sha512>(),
                };
                key.verify(padding, hash, signature).is_ok()
            }
            (Self::Rsa(key), SignatureScheme::RsaPss { salt_len }) => {
                let padding = match digest {
                    DigestAlgorithm::Sha256 => Pss::new_with_salt::<Sha256>(salt_len),
                    DigestAlgorithm::Sha384 => Pss::new_with_salt::<Sha384>(salt_len),
                    DigestAlgorithm::Sha512 => Pss::new_with_salt::<Sha512>(salt_len),
                };
                key.verify(padding, hash, signature).is_ok()
            }
            (Self::P256(key), SignatureScheme::Ecdsa) => {
                p256::ecdsa::Signature::from_der(signature)
                    .is_ok_and(|signature| key.verify_prehash(hash, &signature).is_ok())
            }
            (Self::P384(key), SignatureScheme::Ecdsa) => {
                p384::ecdsa::Signature::from_der(signature)
                    .is_ok_and(|signature| key.verify_prehash(hash, &signature).is_ok())
            }
            _ => false,
        };
        if is_match {
            Ok(())
        } else {
            Err(VerificationError::Mismatch)
        }
    }

    /// The DER encoding of an ECDSA signature given as two numbers of fixed length, which is
    /// how browsers return it; `None` when `signature` is none for this key.
    pub(crate) fn encode_fixed_signature(&self, signature: &[u8]) -> Option<Vec<u8>> {
        match self {
            Self::Rsa(_) => None,
            Self::P256(_) => p256::ecdsa::Signature::from_slice(signature)
                .ok()
                .map(|signature| signature.to_der().as_bytes().to_vec()),
            Self::P384(_) => p384::ecdsa::Signature::from_slice(signature)
                .ok()
                .map(|signature| signature.to_der().as_bytes().to_vec()),
        }
    }
}
