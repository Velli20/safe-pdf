//! Which later changes a signature permits.

use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ReadResult, object_variant::ObjectVariant,
    pdf_name::PdfName,
};
use pdf_object_writer::{DictionaryEncoder, ObjectStore, ObjectWriteResult, ToPdfObject};

use crate::signature_report::{ChangeKind, ChangePermission};

/// What may change after a certifying signature without invalidating it.
///
/// Data for validating signatures later can be added in any case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CertificationLevel {
    /// Nothing.
    NoChanges,
    /// Filling in the form and signing.
    FormFilling,
    /// Filling in the form, signing and annotating.
    FormFillingAndAnnotations,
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
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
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

/// Reads the parameters of the `DocMDP` transform. An unknown level permits nothing.
impl FromPdfObject for CertificationLevel {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let number: Option<i64> = context.dictionary()?.optional(b"P")?;
        Ok(match number {
            None | Some(2) => Self::FormFilling,
            Some(3) => Self::FormFillingAndAnnotations,
            Some(_) => Self::NoChanges,
        })
    }
}

/// The form fields that must not change after signing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FieldLock {
    /// All of them.
    All,
    /// These, and those below them.
    Only(Vec<String>),
    /// All others.
    AllBut(Vec<String>),
}

/// Reads a signature field lock dictionary or the parameters of the `FieldMDP` transform. An
/// unknown action locks all fields.
impl FromPdfObject for FieldLock {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut context = context.dictionary()?;
        let action: Option<PdfName> = context.optional(b"Action")?;
        let fields = context.optional_list(b"Fields")?;
        Ok(match action.as_ref().map(PdfName::as_bytes) {
            Some(b"Include") => Self::Only(fields),
            Some(b"Exclude") => Self::AllBut(fields),
            _ => Self::All,
        })
    }
}

impl FieldLock {
    /// Whether the field with the full name `field` must not change.
    fn locks(&self, field: &str) -> bool {
        match self {
            Self::All => true,
            Self::Only(names) => names.iter().any(|name| self.covers(name, field)),
            Self::AllBut(names) => !names.iter().any(|name| self.covers(name, field)),
        }
    }

    /// Whether `name` is the field `field` or a group it is in.
    fn covers(&self, name: &str, field: &str) -> bool {
        field
            .strip_prefix(name)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    }
}

/// The later changes that a signature permits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ModificationPolicy {
    /// What the certification of the document permits. Without one, everything that does not
    /// change the content of the document is permitted.
    pub(crate) level: CertificationLevel,
    /// The fields that must not change.
    pub(crate) locks: Vec<FieldLock>,
}

impl ModificationPolicy {
    /// Whether a change of the kind `kind`, to `field` if it is about one, is permitted.
    pub(crate) fn judge(&self, kind: ChangeKind, field: Option<&str>) -> ChangePermission {
        let is_permitted = match kind {
            ChangeKind::ValidationData => true,
            ChangeKind::Unknown => return ChangePermission::Undetermined,
            _ if self.level == CertificationLevel::NoChanges => false,
            ChangeKind::FormFilling | ChangeKind::Signing => {
                !field.is_some_and(|field| self.locks.iter().any(|lock| lock.locks(field)))
            }
            ChangeKind::Metadata => true,
            ChangeKind::Annotation => self.level == CertificationLevel::FormFillingAndAnnotations,
            ChangeKind::LogicalStructure | ChangeKind::XfaForm => {
                return ChangePermission::Undetermined;
            }
            ChangeKind::FormStructure
            | ChangeKind::Signature
            | ChangeKind::PageContent
            | ChangeKind::PageOrder
            | ChangeKind::Document
            | ChangeKind::Encryption => false,
        };
        if is_permitted {
            ChangePermission::Permitted
        } else {
            ChangePermission::NotPermitted
        }
    }
}
