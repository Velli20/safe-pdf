//! The parts of a document, without where they are on its pages.

use pdf_graphics::{TextAlignment, size::Size};

use crate::{exported_image::ExportedImage, list_label::ListLabel, rich_text::RichText};

/// A document as a sequence of blocks.
#[derive(Debug, Clone, Default)]
pub struct DocumentBlocks {
    /// What is known about the document as a whole.
    pub properties: DocumentProperties,
    /// The blocks in the order they are read in.
    pub blocks: Vec<Block>,
    /// The images, which blocks refer to by their index.
    pub images: Vec<ExportedImage>,
    /// How many images were left out because they cannot be decoded.
    pub unreadable_images: usize,
}

/// What is known about a document as a whole.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DocumentProperties {
    /// The title.
    pub title: Option<String>,
    /// The authors.
    pub authors: Vec<String>,
    /// The natural language, such as `en-US`.
    pub language: Option<String>,
    /// The size of the first page as displayed, in points.
    pub page_size: Option<Size>,
    /// The font size of most of the text, in points.
    pub text_size: Option<f32>,
    /// The font sizes of headings, from the first level on, in points.
    pub heading_sizes: Vec<f32>,
}

/// Part of a document.
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    /// A heading.
    Heading(Heading),
    /// A paragraph.
    Paragraph(Paragraph),
    /// A list.
    List(List),
    /// A table.
    Table(Table),
    /// An image.
    Image(PlacedImage),
}

/// A heading.
#[derive(Debug, Clone, PartialEq)]
pub struct Heading {
    /// The level, from 1 to [`Self::DEEPEST_LEVEL`].
    pub level: u8,
    /// The text.
    pub text: RichText,
    /// Whether it is read from right to left.
    pub is_right_to_left: bool,
}

impl Heading {
    /// The deepest level that all formats have.
    pub const DEEPEST_LEVEL: u8 = 6;
}

/// A paragraph.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Paragraph {
    /// The text.
    pub text: RichText,
    /// How its lines fill the width.
    pub alignment: TextAlignment,
    /// Whether it is read from right to left.
    pub is_right_to_left: bool,
}

/// A list, with those nested in it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct List {
    /// The items in the order they are read in.
    pub items: Vec<ListItem>,
}

/// An item of a list.
#[derive(Debug, Clone, PartialEq)]
pub struct ListItem {
    /// How deep it is nested, from 0. It is at most one more than that of the item before.
    pub level: usize,
    /// The bullet or number.
    pub label: ListLabel,
    /// The text after it.
    pub text: RichText,
    /// Whether it is read from right to left.
    pub is_right_to_left: bool,
}

/// A table.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Table {
    /// How many rows there are.
    pub rows: usize,
    /// How many columns there are.
    pub columns: usize,
    /// How many rows at the top are headers.
    pub header_rows: usize,
    /// The cells by row and column, without overlaps. Other places are empty.
    pub cells: Vec<TableCell>,
    /// Whether lines are drawn between the cells.
    pub has_borders: bool,
    /// Whether the first column is on the right.
    pub is_right_to_left: bool,
}

impl Table {
    /// The index of the cell at each place, row by row.
    pub(crate) fn places(&self) -> Vec<Vec<Option<usize>>> {
        let mut places = vec![vec![None; self.columns]; self.rows];
        for (index, cell) in self.cells.iter().enumerate() {
            let rows = places.iter_mut().skip(cell.row).take(cell.row_span);
            for row in rows {
                for place in row.iter_mut().skip(cell.column).take(cell.column_span) {
                    *place = Some(index);
                }
            }
        }
        places
    }
}

/// A cell of a table.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableCell {
    /// The index of its first row.
    pub row: usize,
    /// The index of its first column.
    pub column: usize,
    /// How many rows it takes, at least one.
    pub row_span: usize,
    /// How many columns it takes, at least one.
    pub column_span: usize,
    /// The text.
    pub paragraphs: Vec<Paragraph>,
}

/// An image where it is in the text.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedImage {
    /// The index among the images of the document.
    pub image: usize,
    /// The size it is shown at, in points.
    pub size: Size,
    /// What it shows, for readers who cannot see it.
    pub description: Option<String>,
}
