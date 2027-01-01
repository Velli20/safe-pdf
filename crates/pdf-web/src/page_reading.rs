//! What a page says, as the browser host gets it in JSON.

use pdf_graphics::{quad::Quad, rect::Rect};
use pdf_page_content::{
    PageReading, ReadingContent, ReadingNode, ReadingOrigin, ReadingText, TextProperties,
};
use pdf_structure::{DocumentStructure, HeaderScope, StructureRole};
use serde::Serialize;

use crate::web_quad::WebQuad;

/// The content of a page in the order it is read.
///
/// Places are in page space, and `page_to_device` maps them to a mounted page.
#[derive(Debug, Clone, Serialize)]
pub struct WebPageReading {
    /// The natural language of the document, such as `en-US`.
    pub language: Option<String>,
    /// Whether the document has tags.
    pub is_tagged: bool,
    /// What the page consists of.
    pub nodes: Vec<WebReadingNode>,
}

/// Part of a page with a meaning, such as a heading.
#[derive(Debug, Clone, Serialize)]
pub struct WebReadingNode {
    /// What it is, as the name PDF has for it: `H1` to `H6` and deeper for headings, `P` for a
    /// paragraph, `L`, `LI`, `Lbl` and `LBody` for lists, their items and the label and content of
    /// each, `Table`, `TR`, `TH` and `TD` for tables, `Figure`, `Link` and so on. A type of the
    /// document's own is given as the one it stands for.
    pub role: String,
    /// How that is known: `tagged` when the document says so, `detected` when it is guessed, or
    /// `untagged` when it is guessed for a part that a document with tags does not tag. Where the
    /// latter belongs is not known, so it comes last.
    pub origin: &'static str,
    /// A description to read out instead of the content.
    pub alternative_text: Option<String>,
    /// The text to read out instead of the content. It comes before `alternative_text`.
    pub actual_text: Option<String>,
    /// What an abbreviation stands for.
    pub expansion: Option<String>,
    /// The natural language, when it differs from the one around it.
    pub language: Option<String>,
    /// The number of columns a cell covers.
    pub columns: usize,
    /// The number of rows a cell covers.
    pub rows: usize,
    /// The cells that a table header is for: `row`, `column` or `both`, if it is stated.
    pub scope: Option<&'static str>,
    /// Whether the items of a list are numbered.
    pub is_numbered: bool,
    /// Whether it began on another page. Its texts, which are those of the whole part, were read
    /// there already.
    pub is_continued: bool,
    /// The content.
    pub content: Vec<WebReadingContent>,
}

/// Something in a part of a page.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WebReadingContent {
    /// Text.
    Text {
        /// The text. Lines are joined by a space where one belongs.
        text: String,
        /// Its place, with one area for each line.
        quads: Vec<WebQuad>,
        /// The natural language, when it differs from the one around it.
        language: Option<String>,
        /// What an abbreviation stands for.
        expansion: Option<String>,
    },
    /// An image.
    Image {
        /// Its place.
        quad: WebQuad,
        /// A description of it.
        alternative_text: Option<String>,
    },
    /// Lines and other shapes, which the part they are in describes.
    Shapes {
        /// Their place.
        quad: WebQuad,
    },
    /// An annotation, such as a link or form field.
    Annotation {
        /// The number of its object in the file.
        object_number: u32,
        /// Its place.
        quad: Option<WebQuad>,
    },
    /// Another part.
    Node(WebReadingNode),
}

impl WebPageReading {
    /// Describes `reading`, a page of the document with the structure `structure`.
    pub(crate) fn new(reading: PageReading, structure: &DocumentStructure) -> Self {
        Self {
            language: structure.language.clone(),
            is_tagged: structure.is_tagged(),
            nodes: reading.nodes.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<ReadingNode> for WebReadingNode {
    fn from(node: ReadingNode) -> Self {
        let role = node.role.standard();
        let scope = match role {
            StructureRole::TableHeader(HeaderScope::Row) => Some("row"),
            StructureRole::TableHeader(HeaderScope::Column) => Some("column"),
            StructureRole::TableHeader(HeaderScope::Both) => Some("both"),
            _ => None,
        };
        let is_numbered = match role {
            StructureRole::List(numbering) => numbering.is_ordered(),
            _ => false,
        };
        Self {
            role: role.to_string(),
            origin: match node.origin {
                ReadingOrigin::Tagged(_) => "tagged",
                ReadingOrigin::Untagged => "untagged",
                ReadingOrigin::Detected => "detected",
            },
            alternative_text: node.alternative_text,
            actual_text: node.actual_text,
            expansion: node.expansion,
            language: node.language,
            columns: node.cell_span.columns,
            rows: node.cell_span.rows,
            scope,
            is_numbered,
            is_continued: node.is_continued,
            content: node.content.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<ReadingContent> for WebReadingContent {
    fn from(content: ReadingContent) -> Self {
        let quad = |bounds: Rect| WebQuad::from(Quad::from(bounds));
        match content {
            ReadingContent::Text(ReadingText {
                text,
                areas,
                properties:
                    TextProperties {
                        language,
                        expansion,
                    },
            }) => Self::Text {
                text,
                quads: areas.into_iter().map(Into::into).collect(),
                language,
                expansion,
            },
            ReadingContent::Image(image) => Self::Image {
                quad: quad(image.bounds),
                alternative_text: image.alternative_text,
            },
            ReadingContent::Shapes(extent) => Self::Shapes { quad: quad(extent) },
            ReadingContent::Annotation(annotation) => Self::Annotation {
                object_number: annotation.object.number,
                quad: annotation.bounds.map(quad),
            },
            ReadingContent::Node(node) => Self::Node(node.into()),
        }
    }
}
