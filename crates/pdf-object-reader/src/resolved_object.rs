//! Objects whose top-level reference chain has been followed.

use crate::object_kind::ObjectKind;
use crate::object_variant::ObjectVariant;
use crate::pdf_object::PdfObject;

/// An object whose top-level reference chain has been followed; never a reference.
///
/// A direct object is borrowed rather than copied, and an indirect one shares the cached
/// object it was loaded as.
#[derive(Debug, Clone)]
pub enum ResolvedObject<'object> {
    /// The object given was already direct.
    Direct(&'object ObjectVariant),
    /// The object the reference chain ends at.
    Loaded(PdfObject),
}

impl ResolvedObject<'_> {
    /// Returns the resolved value.
    pub fn value(&self) -> &ObjectVariant {
        match self {
            Self::Direct(object) => object,
            Self::Loaded(object) => object.value(),
        }
    }

    /// Returns the runtime kind of the resolved value.
    pub fn kind(&self) -> ObjectKind {
        self.value().kind()
    }
}
