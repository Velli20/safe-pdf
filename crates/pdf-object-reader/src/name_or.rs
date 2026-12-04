//! Entries given either as a name or as an object.

use std::any::TypeId;

use crate::context::ObjectContext;
use crate::decode::FromPdfObject;
use crate::error::ReadResult;
use crate::pdf_name::PdfName;
use crate::reader::ObjectAccess;

/// A value that a PDF entry gives either as a name or as an object of type `T`.
///
/// Entries such as `/SMask` and `/TR` accept a sentinel name (`/None`, `/Identity`)
/// in place of the object they otherwise hold.
#[derive(Debug, Clone, PartialEq)]
pub enum NameOr<T> {
    /// The entry is a name.
    Name(PdfName),
    /// The entry is any other object, decoded as `T`.
    Value(T),
}

/// Decodes a name as [`NameOr::Name`] and delegates every other value to `T`.
impl<T: FromPdfObject> FromPdfObject for NameOr<T> {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        if context.object().is_name() {
            context.decode().map(Self::Name)
        } else {
            T::from_pdf_object(context).map(Self::Value)
        }
    }

    #[inline]
    fn cycle_key() -> TypeId {
        T::cycle_key()
    }
}
