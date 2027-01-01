//! The order in which the keyboard reaches the annotations of a page.

use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ObjectReadError, ReadResult,
    object_variant::ObjectVariant, pdf_name::PdfName,
};
use pdf_object_writer::{ObjectStore, ObjectWriteResult, ToPdfObject};

/// The order in which the tab key goes through the annotations of a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TabOrder {
    /// Row by row, in the reading direction of the document.
    Row,
    /// Column by column.
    Column,
    /// The order of the logical structure.
    Structure,
    /// The order in which the page lists its annotations. Defined by PDF 2.0.
    Annotations,
    /// The order in which the page lists its widgets, and then row by row through the other
    /// annotations. Defined by PDF 2.0.
    Widgets,
}

impl TabOrder {
    /// The name of the order in a page.
    fn name(self) -> &'static [u8] {
        match self {
            Self::Row => b"R",
            Self::Column => b"C",
            Self::Structure => b"S",
            Self::Annotations => b"A",
            Self::Widgets => b"W",
        }
    }
}

impl FromPdfObject for TabOrder {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let name: PdfName = context.decode()?;
        match name.as_bytes() {
            b"R" => Ok(Self::Row),
            b"C" => Ok(Self::Column),
            b"S" => Ok(Self::Structure),
            b"A" => Ok(Self::Annotations),
            b"W" => Ok(Self::Widgets),
            _ => Err(ObjectReadError::Decode {
                target: "tab order",
                source: "unknown name".into(),
            }),
        }
    }
}

impl ToPdfObject for TabOrder {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        Ok(ObjectVariant::name_from_bytes(self.name()))
    }
}
