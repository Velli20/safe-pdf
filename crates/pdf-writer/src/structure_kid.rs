//! What structure elements list.

use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ReadResult, object_id::ObjectId,
    object_kind::ObjectKind, object_variant::ObjectVariant, pdf_name::PdfName,
};

/// Something in the `/K` of a structure element or of the root.
#[derive(Debug)]
pub(crate) enum StructureKid {
    /// Marked content.
    Content(ContentKid),
    /// An annotation or external object.
    Object {
        /// The page it is on, if that is stated.
        page: Option<ObjectId>,
        /// The object.
        object: Option<ObjectId>,
    },
    /// Another element.
    Element,
    /// Nothing, since it was removed.
    Missing,
    /// A dictionary that does not tell what it is.
    Unknown,
}

/// Marked content in a structure element.
#[derive(Debug)]
pub(crate) struct ContentKid {
    /// The page it is on, if that is stated.
    pub(crate) page: Option<ObjectId>,
    /// The form that draws it, if the page does not.
    pub(crate) stream: Option<ObjectId>,
    /// Its identifier.
    pub(crate) identifier: Option<i64>,
}

impl FromPdfObject for StructureKid {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        match context.object() {
            ObjectVariant::Integer(identifier) => {
                return Ok(Self::Content(ContentKid {
                    page: None,
                    stream: None,
                    identifier: Some(*identifier),
                }));
            }
            object if object.kind() == ObjectKind::Null => return Ok(Self::Missing),
            _ => {}
        }
        let mut entries = context.dictionary()?;
        if entries.contains(b"S") {
            return Ok(Self::Element);
        }
        let kind: Option<PdfName> = entries.lenient(b"Type");
        let is_kind = |name: &[u8]| kind.as_ref().is_some_and(|kind| kind.as_bytes() == name);
        let page = entries.reference(b"Pg");
        if is_kind(b"OBJR") || entries.contains(b"Obj") {
            let object = entries.reference(b"Obj");
            return Ok(Self::Object { page, object });
        }
        if is_kind(b"MCR") || entries.contains(b"MCID") {
            return Ok(Self::Content(ContentKid {
                page,
                stream: entries.reference(b"Stm"),
                identifier: entries.lenient(b"MCID"),
            }));
        }
        Ok(Self::Unknown)
    }
}
