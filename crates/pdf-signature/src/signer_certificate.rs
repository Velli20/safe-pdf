//! What a certificate says about its owner.

use std::time::SystemTime;

use const_oid::db::rfc4519::COMMON_NAME;
use der::{
    Encode,
    asn1::{BmpString, PrintableStringRef, TeletexStringRef, Utf8StringRef},
};
use x509_cert::{Certificate, name::Name};

/// The certificate that a signature names as that of its signer.
///
/// It only tells who signed when the signature is intact and the certificate trusted. Anyone
/// can make a certificate with any name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignerCertificate {
    /// The name of the owner, if stated.
    pub common_name: Option<String>,
    /// All the certificate says about the owner, such as `CN=Jane Doe,O=Example`.
    pub subject: String,
    /// The same about who issued it.
    pub issuer: String,
    /// The serial number in hexadecimal digits.
    pub serial_number: String,
    /// From when it is valid.
    pub not_before: SystemTime,
    /// Until when it is valid.
    pub not_after: SystemTime,
    /// The certificate in DER format.
    pub der: Vec<u8>,
}

impl SignerCertificate {
    /// Describes `certificate`.
    pub(crate) fn new(certificate: &Certificate) -> Self {
        let content = &certificate.tbs_certificate;
        let serial_number = content.serial_number.as_bytes().iter();
        Self {
            common_name: CommonName(&content.subject).text(),
            subject: content.subject.to_string(),
            issuer: content.issuer.to_string(),
            serial_number: serial_number.map(|byte| format!("{byte:02X}")).collect(),
            not_before: content.validity.not_before.to_system_time(),
            not_after: content.validity.not_after.to_system_time(),
            der: certificate.to_der().unwrap_or_default(),
        }
    }
}

/// The common name in a longer one.
struct CommonName<'a>(&'a Name);

impl CommonName<'_> {
    /// The name as text, in whichever of the usual encodings it is.
    fn text(&self) -> Option<String> {
        let Self(name) = self;
        let mut attributes = name.0.iter().flat_map(|part| part.0.iter());
        let value = &attributes.find(|part| part.oid == COMMON_NAME)?.value;
        if let Ok(text) = value.decode_as::<Utf8StringRef<'_>>() {
            return Some(text.to_string());
        }
        if let Ok(text) = value.decode_as::<PrintableStringRef<'_>>() {
            return Some(text.to_string());
        }
        if let Ok(text) = value.decode_as::<TeletexStringRef<'_>>() {
            return Some(text.to_string());
        }
        value
            .decode_as::<BmpString>()
            .ok()
            .map(|text| text.to_string())
    }
}
