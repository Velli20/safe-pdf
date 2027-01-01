//! Digital signatures.

use std::slice;

use pdf_object_reader::{BoxedError, object_variant::ObjectVariant};
use pdf_object_writer::{
    DictionaryEncoder, ObjectStore, ObjectWriteResult, TextString, ToPdfObject,
};
use pdf_signature::{CertificationLevel, SignatureFormat};

use crate::pdf_date::PdfDate;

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

/// A signature to add on saving.
///
/// The field created for it shows nothing on the page. A field the document has already keeps
/// its appearance, and restrictions it places on its signature are not checked. Neither
/// timestamps nor data for long-term validation are added to the document; a timestamp can be
/// part of the container.
#[derive(Debug, Clone)]
pub struct SignatureRequest {
    /// The format of the container.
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
impl ToPdfObject for SignatureRequest {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"Sig");
        dictionary.name(b"Filter", b"Adobe.PPKLite");
        dictionary.name(b"SubFilter", self.format.name());
        dictionary.entry(b"M", &self.signed_at)?;
        dictionary.optional(b"Reason", self.reason.as_deref().map(TextString))?;
        dictionary.optional(b"Location", self.location.as_deref().map(TextString))?;
        if let Some(certification) = &self.certification {
            dictionary.entry(b"Reference", slice::from_ref(certification))?;
        }
        Ok(dictionary.finish())
    }
}
