//! Standard structure types.

use std::borrow::Cow;

use pdf_object_reader::pdf_name::PdfName;
use pdf_object_writer::PdfVersion;

use crate::error::{StructureError, StructureResult};

/// The deepest heading PDF 1.7 has a type for.
const DEEPEST_1_7_HEADING: u8 = 6;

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
    /// An annotation other than a link or a form field.
    Annotation,
    /// A list.
    List(ListNumbering),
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
    TableHeader(HeaderScope),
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

/// How the items of a list are labeled.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ListNumbering {
    /// The items have no labels.
    #[default]
    None,
    /// Solid circular bullets.
    Disc,
    /// Open circular bullets.
    Circle,
    /// Solid square bullets.
    Square,
    /// Decimal numbers.
    Decimal,
    /// Uppercase Roman numerals.
    UpperRoman,
    /// Lowercase Roman numerals.
    LowerRoman,
    /// Uppercase letters.
    UpperAlpha,
    /// Lowercase letters.
    LowerAlpha,
}

/// The cells a table header describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderScope {
    /// Those in its row.
    Row,
    /// Those in its column.
    Column,
    /// Those in its row and its column.
    Both,
}

impl ListNumbering {
    /// The name PDF gives the numbering.
    #[must_use]
    pub fn pdf_name(self) -> &'static [u8] {
        match self {
            Self::None => b"None",
            Self::Disc => b"Disc",
            Self::Circle => b"Circle",
            Self::Square => b"Square",
            Self::Decimal => b"Decimal",
            Self::UpperRoman => b"UpperRoman",
            Self::LowerRoman => b"LowerRoman",
            Self::UpperAlpha => b"UpperAlpha",
            Self::LowerAlpha => b"LowerAlpha",
        }
    }
}

impl HeaderScope {
    /// The name PDF gives the scope.
    #[must_use]
    pub fn pdf_name(self) -> &'static [u8] {
        match self {
            Self::Row => b"Row",
            Self::Column => b"Column",
            Self::Both => b"Both",
        }
    }
}

impl StructureRole {
    /// The name of the type among those of `version`.
    ///
    /// # Errors
    /// Fails for a heading of level 0.
    pub fn name(&self, version: PdfVersion) -> StructureResult<Cow<'_, [u8]>> {
        let name: &[u8] = match self {
            Self::Document => b"Document",
            Self::Section => b"Sect",
            Self::Title => b"Title",
            Self::Heading(0) => return Err(StructureError::InvalidHeadingLevel),
            Self::Heading(level) => return Ok(format!("H{level}").into_bytes().into()),
            Self::Paragraph => b"P",
            Self::Span => b"Span",
            Self::Link => b"Link",
            Self::Annotation => b"Annot",
            Self::List(_) => b"L",
            Self::ListItem => b"LI",
            Self::ListLabel => b"Lbl",
            Self::ListBody => b"LBody",
            Self::Table => b"Table",
            Self::TableRow => b"TR",
            Self::TableHeader(_) => b"TH",
            Self::TableData => b"TD",
            Self::Figure => b"Figure",
            Self::Caption => b"Caption",
            Self::Formula => b"Formula",
            Self::Form => b"Form",
            Self::Note => match version {
                PdfVersion::V1_7 => b"Note",
                PdfVersion::V2_0 => b"FENote",
            },
            Self::Custom { name, .. } => name.as_bytes(),
        };
        Ok(name.into())
    }

    /// The type this one has to be mapped to, since PDF 1.7 does not define it.
    #[must_use]
    pub fn mapped_to(&self) -> Option<&StructureRole> {
        match self {
            Self::Custom { standard, .. } => Some(standard),
            Self::Title => Some(&Self::Paragraph),
            Self::Heading(level) if *level > DEEPEST_1_7_HEADING => Some(&Self::Paragraph),
            _ => None,
        }
    }

    /// The type itself, or the standard one a type of the document's own is mapped to.
    #[must_use]
    pub fn standard(&self) -> &StructureRole {
        match self {
            Self::Custom { standard, .. } => standard.standard(),
            _ => self,
        }
    }

    /// Whether an element of this standard type can contain one of the standard type `child`.
    #[must_use]
    pub fn allows_child(&self, child: &Self) -> bool {
        match self {
            Self::List(_) => matches!(child, Self::List(_) | Self::ListItem | Self::Caption),
            Self::ListItem => matches!(child, Self::ListLabel | Self::ListBody),
            Self::Table => matches!(child, Self::TableRow | Self::Caption),
            Self::TableRow => matches!(child, Self::TableHeader(_) | Self::TableData),
            _ => !matches!(
                child,
                Self::ListItem
                    | Self::ListBody
                    | Self::TableRow
                    | Self::TableHeader(_)
                    | Self::TableData
            ),
        }
    }

    /// Whether an element of this standard type can contain anything but elements.
    #[must_use]
    pub fn allows_content(&self) -> bool {
        !matches!(
            self,
            Self::List(_) | Self::ListItem | Self::Table | Self::TableRow
        )
    }
}
