//! Certificates given by the caller.

use der::{Decode, Reader, SliceReader};
use thiserror::Error;
use x509_cert::Certificate;

/// What precedes a certificate in the PEM format.
const PEM_HEADER: &[u8] = b"-----BEGIN CERTIFICATE-----";

/// A file holds no certificates that can be read.
#[derive(Debug, Error)]
pub enum CertificateError {
    /// The file is empty.
    #[error("there is no certificate")]
    Missing,
    /// A certificate is damaged.
    #[error("a certificate cannot be read: {0}")]
    Malformed(#[from] der::Error),
}

/// X.509 certificates.
#[derive(Debug, Clone, Default)]
pub struct CertificateList {
    /// The certificates, in the order they were given.
    pub(crate) certificates: Vec<Certificate>,
}

impl CertificateList {
    /// Reads one or more certificates, one after another, in PEM or DER format.
    ///
    /// # Errors
    /// Fails when there is none, or one of them cannot be read.
    pub fn parse(file: &[u8]) -> Result<Self, CertificateError> {
        if file.trim_ascii().is_empty() {
            return Err(CertificateError::Missing);
        }
        let is_pem = file
            .windows(PEM_HEADER.len())
            .any(|window| window == PEM_HEADER);
        if is_pem {
            let certificates = Certificate::load_pem_chain(file.trim_ascii_end())?;
            return Ok(Self { certificates });
        }
        let mut reader = SliceReader::new(file)?;
        let mut certificates = Vec::new();
        while !reader.is_finished() {
            certificates.push(Certificate::decode(&mut reader)?);
        }
        Ok(Self { certificates })
    }

    /// Adds the certificates of `other`.
    pub fn extend(&mut self, other: Self) {
        self.certificates.extend(other.certificates);
    }

    /// The number of certificates.
    #[must_use]
    pub fn len(&self) -> usize {
        self.certificates.len()
    }

    /// Whether there are no certificates.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.certificates.is_empty()
    }
}
