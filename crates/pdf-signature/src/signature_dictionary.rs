//! Signature dictionaries.

use std::sync::Arc;

use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ReadResult, pdf_name::PdfName,
};

use crate::{
    modification_policy::{CertificationLevel, FieldLock},
    signature_format::SignatureFormat,
};

/// The value of a signature field.
#[derive(Debug, Clone)]
pub(crate) struct SignatureDictionary {
    /// The format of the container.
    pub(crate) sub_filter: Option<PdfName>,
    /// The container, with the zeros after it.
    pub(crate) contents: Arc<[u8]>,
    /// The parts of the file that are signed, as offsets followed by lengths.
    pub(crate) byte_range: Vec<i64>,
    /// The restrictions on later changes.
    pub(crate) references: Vec<SignatureReference>,
    /// The name of the signer.
    pub(crate) name: Option<String>,
    /// When it was signed.
    pub(crate) signed_at: Option<String>,
    /// Why it was signed.
    pub(crate) reason: Option<String>,
    /// Where it was signed.
    pub(crate) location: Option<String>,
}

impl FromPdfObject for SignatureDictionary {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut context = context.dictionary()?;
        Ok(Self {
            sub_filter: context.lenient(b"SubFilter"),
            contents: context.required(b"Contents")?,
            byte_range: context.optional(b"ByteRange")?.unwrap_or_default(),
            references: context.optional_list(b"Reference")?,
            name: context.lenient(b"Name"),
            signed_at: context.lenient(b"M"),
            reason: context.lenient(b"Reason"),
            location: context.lenient(b"Location"),
        })
    }
}

impl SignatureDictionary {
    /// The format of the container, if it is a supported one.
    pub(crate) fn format(&self) -> Option<SignatureFormat> {
        SignatureFormat::try_from(self.sub_filter.as_ref()?).ok()
    }

    /// The changes this permits, if it certifies the document.
    pub(crate) fn certification(&self) -> Option<CertificationLevel> {
        let levels = self.references.iter().filter_map(|reference| {
            let SignatureReference::Document(level) = reference else {
                return None;
            };
            Some(*level)
        });
        levels.min()
    }

    /// The fields this locks.
    pub(crate) fn locks(&self) -> impl Iterator<Item = &FieldLock> {
        self.references.iter().filter_map(|reference| {
            let SignatureReference::Fields(lock) = reference else {
                return None;
            };
            Some(lock)
        })
    }

    /// Where the signed part of the file ends, as far as the dictionary tells.
    pub(crate) fn signed_end(&self) -> i64 {
        let [_, _, start, length] = self.byte_range.as_slice() else {
            return i64::MAX;
        };
        start.saturating_add(*length)
    }
}

/// A restriction on later changes.
#[derive(Debug, Clone)]
pub(crate) enum SignatureReference {
    /// The document may only be changed in these ways.
    Document(CertificationLevel),
    /// Some fields must not be changed.
    Fields(FieldLock),
    /// Something that is no restriction.
    Other,
}

impl FromPdfObject for SignatureReference {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut context = context.dictionary()?;
        let method: Option<PdfName> = context.optional(b"TransformMethod")?;
        Ok(match method.as_ref().map(PdfName::as_bytes) {
            Some(b"DocMDP") => {
                let level = context.optional(b"TransformParams")?;
                Self::Document(level.unwrap_or(CertificationLevel::FormFilling))
            }
            Some(b"FieldMDP") => {
                let lock = context.optional(b"TransformParams")?;
                Self::Fields(lock.unwrap_or(FieldLock::All))
            }
            _ => Self::Other,
        })
    }
}
