//! Digital signatures.

use pdf_object_reader::{BoxedError, object_variant::ObjectVariant};

use crate::{
    error::WriteResult, object_store::ObjectStore, pdf_date::PdfDate, to_pdf_object::ToPdfObject,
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

/// A signature dictionary with room for the signature. Its `/Contents` is never encrypted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureValue {
    /// The format of the container.
    pub format: SignatureFormat,
    /// Bytes reserved for the container.
    pub reserved_len: usize,
    /// When the document is signed.
    pub signed_at: PdfDate,
    /// Why the document is signed.
    pub reason: Option<String>,
    /// Where the document is signed.
    pub location: Option<String>,
    /// The permitted changes, when this is the document's certifying signature.
    pub certification: Option<CertificationLevel>,
}

impl ToPdfObject for SignatureValue {
    #[expect(unused_variables, reason = "not implemented yet")]
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write the dictionary with fixed-width /ByteRange and /Contents placeholders")
    }
}
