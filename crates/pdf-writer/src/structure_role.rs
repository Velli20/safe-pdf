//! Standard structure types.

use pdf_object_reader::{object_variant::ObjectVariant, pdf_name::PdfName};

use crate::{error::WriteResult, object_store::ObjectStore, to_pdf_object::ToPdfObject};

/// What a structure element is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StructureRole {
    /// The whole document.
    Document,
    /// A part of the document.
    Section,
    /// The document's title, as opposed to a heading in it.
    Title,
    /// A heading, from level 1.
    Heading(u8),
    /// A paragraph.
    Paragraph,
    /// A span of text within a paragraph.
    Span,
    /// A link.
    Link,
    /// A list.
    List,
    /// An item of a list.
    ListItem,
    /// The bullet or number of a list item.
    ListLabel,
    /// The content of a list item.
    ListBody,
    /// A table.
    Table,
    /// A row of a table.
    TableRow,
    /// A header cell of a table.
    TableHeader,
    /// A data cell of a table.
    TableData,
    /// A figure.
    Figure,
    /// A caption of a figure or table.
    Caption,
    /// A formula.
    Formula,
    /// A form field.
    Form,
    /// A footnote or endnote.
    Note,
    /// A type of the document's own, mapped to a standard one.
    Custom {
        /// The type's name.
        name: PdfName,
        /// The standard type it is treated as.
        standard: Box<StructureRole>,
    },
}

impl ToPdfObject for StructureRole {
    #[expect(unused_variables, reason = "not implemented yet")]
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write the structure type name")
    }
}
