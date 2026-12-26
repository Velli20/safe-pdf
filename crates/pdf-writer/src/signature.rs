//! Digital signatures.

use std::slice;

use pdf_object_reader::{BoxedError, object_variant::ObjectVariant};

use crate::{
    dictionary_encoder::DictionaryEncoder,
    error::WriteResult,
    object_store::ObjectStore,
    pdf_date::PdfDate,
    to_pdf_object::{TextString, ToPdfObject},
};

/// Signs with a key this crate never sees, such as one in a hardware token.
pub trait Signer {
    /// The most bytes [`Self::sign`] returns, which are reserved in the file.
    fn max_signature_len(&self) -> usize;

    /// Signs a file and returns a DER-encoded CMS container.
    ///
    /// `signed_ranges` are the parts of the file before and after the signature. The digest
    /// is taken over both, one after the other.
    ///
    /// # Errors
    /// Returns the signer's own error.
    fn sign(&self, signed_ranges: [&[u8]; 2]) -> Result<Vec<u8>, BoxedError>;
}

/// The format of the CMS container a signer returns.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SignatureFormat {
    /// PAdES, `/ETSI.CAdES.detached`.
    #[default]
    Pades,
    /// The older `/adbe.pkcs7.detached`.
    Pkcs7Detached,
}

/// What may change after a certifying signature without invalidating it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CertificationLevel {
    /// Nothing.
    NoChanges,
    /// Filling in the form and signing.
    FormFilling,
    /// Filling in the form, signing and annotating.
    FormFillingAndAnnotations,
}

/// A signature to add on saving.
///
/// The field created for it shows nothing on the page. A field the document has already keeps
/// its appearance, and restrictions it places on its signature are not checked. Neither
/// timestamps nor data for long-term validation are added to the document; a timestamp can be
/// part of what the signer returns.
pub struct SignatureRequest<'a> {
    /// Who signs.
    pub signer: &'a dyn Signer,
    /// The format of the signer's containers.
    pub format: SignatureFormat,
    /// The name of the signature field, created if the document has no such field.
    pub field_name: String,
    /// When the document is signed.
    pub signed_at: PdfDate,
    /// Why the document is signed.
    pub reason: Option<String>,
    /// Where the document is signed.
    pub location: Option<String>,
    /// The permitted changes, making this the document's certifying signature.
    pub certification: Option<CertificationLevel>,
}

/// The signature dictionary without `/ByteRange` and `/Contents`, which are written when the
/// rest of the file is complete.
impl ToPdfObject for SignatureRequest<'_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"Sig");
        dictionary.name(b"Filter", b"Adobe.PPKLite");
        dictionary.name(b"SubFilter", self.format.name());
        dictionary.entry(b"M", &TextString(&self.signed_at.to_pdf_date()))?;
        dictionary.optional(b"Reason", self.reason.as_deref().map(TextString).as_ref())?;
        dictionary.optional(
            b"Location",
            self.location.as_deref().map(TextString).as_ref(),
        )?;
        if let Some(certification) = &self.certification {
            dictionary.entry(b"Reference", slice::from_ref(certification))?;
        }
        Ok(dictionary.finish())
    }
}

impl SignatureFormat {
    /// The name PDF has for the format.
    fn name(self) -> &'static [u8] {
        match self {
            Self::Pades => b"ETSI.CAdES.detached",
            Self::Pkcs7Detached => b"adbe.pkcs7.detached",
        }
    }
}

impl CertificationLevel {
    /// The number PDF has for the level.
    fn number(self) -> i64 {
        match self {
            Self::NoChanges => 1,
            Self::FormFilling => 2,
            Self::FormFillingAndAnnotations => 3,
        }
    }
}

/// A signature reference dictionary, which tells how to detect changes that are not permitted.
impl ToPdfObject for CertificationLevel {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let mut parameters = DictionaryEncoder::new(objects);
        parameters.name(b"Type", b"TransformParams");
        parameters.entry(b"P", &self.number())?;
        parameters.name(b"V", b"1.2");
        let parameters = parameters.finish();

        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"SigRef");
        dictionary.name(b"TransformMethod", b"DocMDP");
        dictionary.object(b"TransformParams", parameters);
        Ok(dictionary.finish())
    }
}
