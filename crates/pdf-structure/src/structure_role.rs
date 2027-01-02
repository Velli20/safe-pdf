//! Standard structure types.

use std::{borrow::Cow, fmt};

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
    /// An excerpt of another document.
    DocumentFragment,
    /// A large division of the document, such as one of several volumes.
    Part,
    /// A text that stands on its own.
    Article,
    /// A part of the document.
    Section,
    /// Elements that are grouped without a meaning of their own.
    Division,
    /// A longer quotation, set apart from the text around it.
    BlockQuote,
    /// Content beside the main text.
    Aside,
    /// A table of contents.
    TableOfContents,
    /// An entry of a table of contents.
    TableOfContentsItem,
    /// An index of keywords.
    Index,
    /// Elements that are grouped without telling readers.
    NonStructural,
    /// Elements that only their producer understands.
    Private,
    /// The document's title, as opposed to a heading in it.
    Title,
    /// A heading, from level 1.
    Heading(u8),
    /// A heading whose level is the depth of the elements it is in.
    UnleveledHeading,
    /// A paragraph.
    Paragraph,
    /// A span of text within a paragraph.
    Span,
    /// Emphasized text.
    Emphasis,
    /// Important text.
    Strong,
    /// A part of a block, such as a numbered line.
    SubBlock,
    /// A quotation within a paragraph.
    Quote,
    /// A reference to another place in the document.
    Reference,
    /// The description of a cited source.
    BibliographyEntry,
    /// Program text.
    Code,
    /// Text with annotations that tell its pronunciation.
    Ruby,
    /// The annotated text of a ruby.
    RubyBase,
    /// The annotations of a ruby.
    RubyText,
    /// The punctuation around the annotations of a ruby.
    RubyPunctuation,
    /// A comment set in two small lines within a line.
    Warichu,
    /// The text of a warichu.
    WarichuText,
    /// The punctuation around a warichu.
    WarichuPunctuation,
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
    /// The rows of a table that hold its headers.
    TableHead,
    /// The rows of a table between its head and foot.
    TableBody,
    /// The rows of a table that hold its totals.
    TableFoot,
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
    /// Content that is not part of the document proper.
    Artifact,
    /// A type that is neither standard nor mapped to one, as in damaged documents.
    Unknown(PdfName),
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
    /// Not stated, so that readers have to guess from its place in the table.
    Unstated,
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

    /// Whether the labels tell the order of the items.
    #[must_use]
    pub fn is_ordered(self) -> bool {
        match self {
            Self::None | Self::Disc | Self::Circle | Self::Square => false,
            Self::Decimal
            | Self::UpperRoman
            | Self::LowerRoman
            | Self::UpperAlpha
            | Self::LowerAlpha => true,
        }
    }
}

/// The name of the type in PDF 1.7, as [`StructureRole::name`] returns it.
impl fmt::Display for StructureRole {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = self.name(PdfVersion::V1_7).map_err(|_| fmt::Error)?;
        formatter.write_str(&String::from_utf8_lossy(&name))
    }
}

impl HeaderScope {
    /// The name PDF gives the scope; `None` when it is not stated.
    #[must_use]
    pub fn pdf_name(self) -> Option<&'static [u8]> {
        match self {
            Self::Row => Some(b"Row"),
            Self::Column => Some(b"Column"),
            Self::Both => Some(b"Both"),
            Self::Unstated => None,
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
            Self::DocumentFragment => b"DocumentFragment",
            Self::Part => b"Part",
            Self::Article => b"Art",
            Self::Section => b"Sect",
            Self::Division => b"Div",
            Self::BlockQuote => b"BlockQuote",
            Self::Aside => b"Aside",
            Self::TableOfContents => b"TOC",
            Self::TableOfContentsItem => b"TOCI",
            Self::Index => b"Index",
            Self::NonStructural => b"NonStruct",
            Self::Private => b"Private",
            Self::Title => b"Title",
            Self::Heading(0) => return Err(StructureError::InvalidHeadingLevel),
            Self::Heading(level) => return Ok(format!("H{level}").into_bytes().into()),
            Self::UnleveledHeading => b"H",
            Self::Paragraph => b"P",
            Self::Span => b"Span",
            Self::Emphasis => b"Em",
            Self::Strong => b"Strong",
            Self::SubBlock => b"Sub",
            Self::Quote => b"Quote",
            Self::Reference => b"Reference",
            Self::BibliographyEntry => b"BibEntry",
            Self::Code => b"Code",
            Self::Ruby => b"Ruby",
            Self::RubyBase => b"RB",
            Self::RubyText => b"RT",
            Self::RubyPunctuation => b"RP",
            Self::Warichu => b"Warichu",
            Self::WarichuText => b"WT",
            Self::WarichuPunctuation => b"WP",
            Self::Link => b"Link",
            Self::Annotation => b"Annot",
            Self::List(_) => b"L",
            Self::ListItem => b"LI",
            Self::ListLabel => b"Lbl",
            Self::ListBody => b"LBody",
            Self::Table => b"Table",
            Self::TableHead => b"THead",
            Self::TableBody => b"TBody",
            Self::TableFoot => b"TFoot",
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
            Self::Artifact => b"Artifact",
            Self::Unknown(name) | Self::Custom { name, .. } => name.as_bytes(),
        };
        Ok(name.into())
    }

    /// The standard type called `name`. The numbering of a list and the scope of a table header,
    /// which are not part of the name, are left unstated.
    #[must_use]
    pub fn from_standard_name(name: &[u8]) -> Option<Self> {
        Some(match name {
            b"Document" => Self::Document,
            b"DocumentFragment" => Self::DocumentFragment,
            b"Part" => Self::Part,
            b"Art" => Self::Article,
            b"Sect" => Self::Section,
            b"Div" => Self::Division,
            b"BlockQuote" => Self::BlockQuote,
            b"Aside" => Self::Aside,
            b"TOC" => Self::TableOfContents,
            b"TOCI" => Self::TableOfContentsItem,
            b"Index" => Self::Index,
            b"NonStruct" => Self::NonStructural,
            b"Private" => Self::Private,
            b"Title" => Self::Title,
            b"H" => Self::UnleveledHeading,
            b"P" => Self::Paragraph,
            b"Span" => Self::Span,
            b"Em" => Self::Emphasis,
            b"Strong" => Self::Strong,
            b"Sub" => Self::SubBlock,
            b"Quote" => Self::Quote,
            b"Reference" => Self::Reference,
            b"BibEntry" => Self::BibliographyEntry,
            b"Code" => Self::Code,
            b"Ruby" => Self::Ruby,
            b"RB" => Self::RubyBase,
            b"RT" => Self::RubyText,
            b"RP" => Self::RubyPunctuation,
            b"Warichu" => Self::Warichu,
            b"WT" => Self::WarichuText,
            b"WP" => Self::WarichuPunctuation,
            b"Link" => Self::Link,
            b"Annot" => Self::Annotation,
            b"L" => Self::List(ListNumbering::None),
            b"LI" => Self::ListItem,
            b"Lbl" => Self::ListLabel,
            b"LBody" => Self::ListBody,
            b"Table" => Self::Table,
            b"THead" => Self::TableHead,
            b"TBody" => Self::TableBody,
            b"TFoot" => Self::TableFoot,
            b"TR" => Self::TableRow,
            b"TH" => Self::TableHeader(HeaderScope::Unstated),
            b"TD" => Self::TableData,
            b"Figure" => Self::Figure,
            b"Caption" => Self::Caption,
            b"Formula" => Self::Formula,
            b"Form" => Self::Form,
            b"Note" | b"FENote" => Self::Note,
            b"Artifact" => Self::Artifact,
            _ => return Self::heading_named(name),
        })
    }

    /// The heading whose type is called `name`, such as `H2`.
    fn heading_named(name: &[u8]) -> Option<Self> {
        let digits = name.strip_prefix(b"H")?;
        if digits.first() == Some(&b'0') || !digits.iter().all(u8::is_ascii_digit) {
            return None;
        }
        let level = str::from_utf8(digits).ok()?.parse().ok()?;
        Some(Self::Heading(level))
    }

    /// Whether it is part of a line of text rather than a block of its own.
    #[must_use]
    pub fn is_inline(&self) -> bool {
        matches!(
            self.standard(),
            Self::Span
                | Self::Emphasis
                | Self::Strong
                | Self::SubBlock
                | Self::Quote
                | Self::Reference
                | Self::BibliographyEntry
                | Self::Code
                | Self::Ruby
                | Self::RubyBase
                | Self::RubyText
                | Self::RubyPunctuation
                | Self::Warichu
                | Self::WarichuText
                | Self::WarichuPunctuation
                | Self::Link
                | Self::Annotation
                | Self::Form
        )
    }

    /// Whether it groups the rows of a table.
    #[must_use]
    pub fn is_row_group(&self) -> bool {
        matches!(self, Self::TableHead | Self::TableBody | Self::TableFoot)
    }

    /// Whether it is a cell of a table.
    #[must_use]
    pub fn is_cell(&self) -> bool {
        matches!(self, Self::TableHeader(_) | Self::TableData)
    }

    /// The type this one has to be mapped to, since PDF 1.7 does not define it.
    #[must_use]
    pub fn mapped_to(&self) -> Option<&StructureRole> {
        match self {
            Self::Custom { standard, .. } => Some(standard),
            Self::Title => Some(&Self::Paragraph),
            Self::Emphasis | Self::Strong | Self::SubBlock => Some(&Self::Span),
            Self::Aside | Self::DocumentFragment => Some(&Self::Division),
            Self::Artifact => Some(&Self::NonStructural),
            Self::Heading(level) if *level > DEEPEST_1_7_HEADING => Some(&Self::Paragraph),
            _ => None,
        }
    }

    /// Whether [`Self::mapped_to`] is the type called `name`.
    pub(crate) fn is_mapped_to(&self, name: &[u8]) -> bool {
        let mapped = self.mapped_to().map(|role| role.name(PdfVersion::V1_7));
        mapped.is_some_and(|mapped| mapped.is_ok_and(|mapped| *mapped == *name))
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
            Self::TableOfContents => matches!(
                child,
                Self::TableOfContents | Self::TableOfContentsItem | Self::Caption
            ),
            Self::Table => matches!(child, Self::TableRow | Self::Caption) || child.is_row_group(),
            Self::TableHead | Self::TableBody | Self::TableFoot => *child == Self::TableRow,
            Self::TableRow => matches!(child, Self::TableHeader(_) | Self::TableData),
            _ => !matches!(
                child,
                Self::ListItem
                    | Self::ListBody
                    | Self::TableOfContentsItem
                    | Self::TableHead
                    | Self::TableBody
                    | Self::TableFoot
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
            Self::List(_)
                | Self::ListItem
                | Self::TableOfContents
                | Self::Table
                | Self::TableHead
                | Self::TableBody
                | Self::TableFoot
                | Self::TableRow
        )
    }
}
