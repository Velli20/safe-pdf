//! Digests.

use const_oid::{
    ObjectIdentifier,
    db::rfc5912::{ID_SHA_256, ID_SHA_384, ID_SHA_512},
};
use sha2::{Digest, Sha256, Sha384, Sha512};

use crate::public_key::UnsupportedAlgorithm;

/// A supported digest algorithm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DigestAlgorithm {
    Sha256,
    Sha384,
    Sha512,
}

impl TryFrom<ObjectIdentifier> for DigestAlgorithm {
    type Error = UnsupportedAlgorithm;

    fn try_from(algorithm: ObjectIdentifier) -> Result<Self, Self::Error> {
        match algorithm {
            ID_SHA_256 => Ok(Self::Sha256),
            ID_SHA_384 => Ok(Self::Sha384),
            ID_SHA_512 => Ok(Self::Sha512),
            other => Err(other.into()),
        }
    }
}

impl DigestAlgorithm {
    /// The identifier of the algorithm.
    pub(crate) fn identifier(self) -> ObjectIdentifier {
        match self {
            Self::Sha256 => ID_SHA_256,
            Self::Sha384 => ID_SHA_384,
            Self::Sha512 => ID_SHA_512,
        }
    }

    /// The digest of `parts`, one after another.
    pub(crate) fn digest(self, parts: &[&[u8]]) -> Vec<u8> {
        match self {
            Self::Sha256 => self.run::<Sha256>(parts),
            Self::Sha384 => self.run::<Sha384>(parts),
            Self::Sha512 => self.run::<Sha512>(parts),
        }
    }

    /// The digest that `D` computes of `parts`.
    fn run<D: Digest>(self, parts: &[&[u8]]) -> Vec<u8> {
        let mut digest = D::new();
        for part in parts {
            digest.update(part);
        }
        digest.finalize().to_vec()
    }
}
