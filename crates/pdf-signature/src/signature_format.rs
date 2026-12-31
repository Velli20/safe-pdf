//! The formats of signature containers.

use pdf_object_reader::pdf_name::PdfName;

/// The format of the CMS container of a signature.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SignatureFormat {
    /// PAdES, `/ETSI.CAdES.detached`.
    #[default]
    Pades,
    /// The older `/adbe.pkcs7.detached`.
    Pkcs7Detached,
}

impl SignatureFormat {
    /// The name PDF has for the format.
    #[must_use]
    pub fn name(self) -> &'static [u8] {
        match self {
            Self::Pades => b"ETSI.CAdES.detached",
            Self::Pkcs7Detached => b"adbe.pkcs7.detached",
        }
    }
}

impl TryFrom<&PdfName> for SignatureFormat {
    type Error = ();

    fn try_from(name: &PdfName) -> Result<Self, Self::Error> {
        [Self::Pades, Self::Pkcs7Detached]
            .into_iter()
            .find(|format| format.name() == name.as_bytes())
            .ok_or(())
    }
}
