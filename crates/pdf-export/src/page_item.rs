//! What is on a page, before its role in the document is known.

use pdf_graphics::{Bounds, rect::Rect};
use pdf_page_content::ListMarkerKind;

use crate::document_block::{Paragraph, PlacedImage, Table};

/// Something on a page.
#[derive(Debug, Clone)]
pub(crate) struct PageItem {
    /// Where it is displayed.
    pub(crate) bounds: Rect,
    /// What it is.
    pub(crate) content: ItemContent,
    /// Whether it is the first of a column, so that text can continue from another one.
    pub(crate) starts_column: bool,
}

impl PageItem {
    /// The text, if it is one.
    pub(crate) fn text(&self) -> Option<&TextItem> {
        match &self.content {
            ItemContent::Text(text) => Some(text),
            _ => None,
        }
    }
}

impl Bounds for PageItem {
    fn bounds(&self) -> Option<Rect> {
        Some(self.bounds)
    }
}

/// What is on a page.
#[derive(Debug, Clone)]
pub(crate) enum ItemContent {
    /// A paragraph, which can also be a heading or a list item.
    Text(TextItem),
    /// A table.
    Table(Table),
    /// An image.
    Image(PlacedImage),
}

/// A paragraph of a page.
#[derive(Debug, Clone)]
pub(crate) struct TextItem {
    /// The text after the list marker.
    pub(crate) paragraph: Paragraph,
    /// The list marker.
    pub(crate) marker: Option<ItemMarker>,
    /// The font size of most of it, in points.
    pub(crate) size: f32,
    /// How many rows it has.
    pub(crate) rows: usize,
}

/// The list marker of a paragraph.
#[derive(Debug, Clone)]
pub(crate) struct ItemMarker {
    /// What it consists of.
    pub(crate) kind: ListMarkerKind,
    /// Its characters.
    pub(crate) text: String,
}

impl TextItem {
    /// How many characters it has after the marker.
    pub(crate) fn length(&self) -> usize {
        let runs = self.paragraph.text.runs.iter();
        runs.map(|run| run.text.chars().count()).sum()
    }

    /// The text with the marker, as a paragraph that is not in a list.
    pub(crate) fn into_paragraph(self) -> Paragraph {
        let mut paragraph = self.paragraph;
        if let Some(marker) = self.marker {
            paragraph.text = paragraph.text.after_label(&marker.text);
        }
        paragraph
    }

    /// Whether `next`, the first text of the next column, continues this one.
    pub(crate) fn continues_in(&self, next: &Self) -> bool {
        /// How much the font sizes can differ, in points.
        const SIZE_TOLERANCE: f32 = 0.5;

        if next.marker.is_some() || (self.size - next.size).abs() > SIZE_TOLERANCE {
            return false;
        }
        let text = self.paragraph.text.text();
        let last = text.chars().next_back();
        if last.is_none_or(|last| matches!(last, '.' | '!' | '?' | ':' | ';')) {
            return false;
        }
        let text = next.paragraph.text.text();
        text.chars().next().is_some_and(char::is_lowercase)
    }
}
