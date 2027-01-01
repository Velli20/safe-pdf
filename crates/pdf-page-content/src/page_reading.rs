//! What a page says, in reading order.

use pdf_content_stream::ContentStream;
use pdf_document::page::PdfPage;
use pdf_graphics::{quad::Quad, rect::Rect};
use pdf_object_reader::object_id::ObjectId;
use pdf_structure::{CellSpan, DocumentStructure, StructureElementId, StructureRole};
use pdf_text_engine::FontSystem;

use crate::{
    content_parts::PartReader, content_place::ContentPlace, reading_builder::ReadingBuilder,
    reading_objects::ReadingObjects,
};

/// The content of a page in the order it is read, for readers that cannot see it.
///
/// It follows the tags of the document where there are some. Content that is marked as an artifact,
/// such as a page number, is left out. Other text and images become nodes of their own.
///
/// Without tags, paragraphs and lists are told from the places of the text, which can be wrong.
/// Headings and tables are not told apart then, and annotations are left out.
///
/// Positions are in page space. Hidden layers are read as well, as they are when searching, while
/// lines and other shapes are only read as part of an element with an alternative text.
#[derive(Debug, Clone, Default)]
pub struct PageReading {
    /// What the page consists of.
    pub nodes: Vec<ReadingNode>,
}

/// Part of a page with a meaning, such as a heading.
#[derive(Debug, Clone)]
pub struct ReadingNode {
    /// What it is.
    pub role: StructureRole,
    /// How that is known.
    pub origin: ReadingOrigin,
    /// A description to read out instead of the content.
    pub alternative_text: Option<String>,
    /// The text to read out instead of the content.
    pub actual_text: Option<String>,
    /// What an abbreviation stands for.
    pub expansion: Option<String>,
    /// The natural language, when it differs from the one around it.
    pub language: Option<String>,
    /// The rows and columns covered, for the cells of a table.
    pub cell_span: CellSpan,
    /// Whether it began on another page. Its texts, which are those of the whole element, have
    /// been read there already.
    pub is_continued: bool,
    /// The content, in reading order.
    pub content: Vec<ReadingContent>,
}

/// How it is known what part of a page is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadingOrigin {
    /// The document says so with this element.
    Tagged(StructureElementId),
    /// It is guessed, since the document has tags but neither tags this nor marks it as an
    /// artifact. Where it belongs among the rest is not known, so it comes last.
    Untagged,
    /// It is guessed, since the document has no tags.
    Detected,
}

/// Something in a part of a page.
#[derive(Debug, Clone)]
pub enum ReadingContent {
    /// Text.
    Text(ReadingText),
    /// An image.
    Image(ReadingImage),
    /// Lines and other shapes within this extent, which the element they are in describes.
    Shapes(Rect),
    /// An annotation, such as a link or form field.
    Annotation(ReadingAnnotation),
    /// Another part.
    Node(ReadingNode),
}

/// Text of a page.
#[derive(Debug, Clone)]
pub struct ReadingText {
    /// The text. Lines are joined by a space where one belongs.
    pub text: String,
    /// Where it is: one area for each line.
    pub areas: Vec<Quad>,
    /// What is known about it.
    pub properties: TextProperties,
}

/// What the content of a page says about a text in it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextProperties {
    /// The natural language, when it differs from the one around it.
    pub language: Option<String>,
    /// What an abbreviation stands for.
    pub expansion: Option<String>,
}

/// An image of a page.
#[derive(Debug, Clone)]
pub struct ReadingImage {
    /// The part of it that can be seen.
    pub bounds: Rect,
    /// A description of it.
    pub alternative_text: Option<String>,
}

/// An annotation of a page.
#[derive(Debug, Clone)]
pub struct ReadingAnnotation {
    /// The annotation.
    pub object: ObjectId,
    /// Where it is.
    pub bounds: Option<Rect>,
}

impl PageReading {
    /// Reads `content`, the parsed content of `page`, by the tags in `structure`, that of its
    /// document. A page without a usable page box says nothing.
    ///
    /// Like drawing, this is best-effort: text with unusable fonts and damaged forms are left out.
    #[must_use]
    pub fn read(
        page: &PdfPage,
        content: Option<&ContentStream>,
        structure: &DocumentStructure,
        fonts: &FontSystem,
    ) -> Self {
        let Some(visible) = page.page_bounds(None) else {
            return Self::default();
        };
        let parts = content.map(|content| {
            let resources = page.resources.clone().unwrap_or_default();
            let place = ContentPlace::within(*visible.bounds());
            PartReader::new(fonts, None).read_all(&content.operators, &resources, &place)
        });
        let objects = ReadingObjects::collect(parts.unwrap_or_default(), page.object_id, structure);
        ReadingBuilder::new(page, structure, objects).build()
    }

    /// The text to read out, with each block on a line of its own.
    #[must_use]
    pub fn text(&self) -> String {
        let mut text = String::new();
        for node in &self.nodes {
            node.append_text(&mut text);
        }
        text.trim_end().to_owned()
    }
}

impl ReadingNode {
    /// What to read out instead of the content, if anything.
    #[must_use]
    pub fn replacement(&self) -> Option<&str> {
        let replacement = self.actual_text.as_deref();
        replacement.or(self.alternative_text.as_deref())
    }

    /// The text to read out, with each block on a line of its own.
    #[must_use]
    pub fn text(&self) -> String {
        let mut text = String::new();
        self.append_text(&mut text);
        text.trim_end().to_owned()
    }

    /// Appends the text to read out to `text`.
    fn append_text(&self, text: &mut String) {
        let is_block = !self.role.is_inline();
        if is_block && !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        match self.replacement() {
            Some(replacement) if !self.is_continued => text.push_str(replacement),
            Some(_) => {}
            None => {
                for content in &self.content {
                    match content {
                        ReadingContent::Text(content) => text.push_str(&content.text),
                        ReadingContent::Image(image) => {
                            text.push_str(image.alternative_text.as_deref().unwrap_or_default());
                        }
                        ReadingContent::Shapes(_) | ReadingContent::Annotation(_) => {}
                        ReadingContent::Node(node) => node.append_text(text),
                    }
                }
            }
        }
        if is_block && !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
    }

    /// The extent of what is on the page; `None` when nothing of it can be seen.
    #[must_use]
    pub fn bounds(&self) -> Option<Rect> {
        let extents = self.content.iter().filter_map(ReadingContent::bounds);
        extents.reduce(|all, extent| all.union(&extent))
    }
}

impl ReadingContent {
    /// The extent on the page; `None` when nothing of it can be seen.
    #[must_use]
    pub fn bounds(&self) -> Option<Rect> {
        match self {
            Self::Text(text) => text.bounds(),
            Self::Image(image) => Some(image.bounds),
            Self::Shapes(extent) => Some(*extent),
            Self::Annotation(annotation) => annotation.bounds,
            Self::Node(node) => node.bounds(),
        }
    }
}

impl ReadingText {
    /// The extent of all lines.
    #[must_use]
    pub fn bounds(&self) -> Option<Rect> {
        let areas = self.areas.iter().filter_map(pdf_graphics::Bounds::bounds);
        areas.reduce(|all, area| all.union(&area))
    }
}
