//! Reading of documents into blocks.

use pdf_document::page::PdfPage;
use pdf_page_content::PageContent;
use pdf_text_engine::FontSystem;

use crate::{
    document_block::{Block, DocumentBlocks, DocumentProperties, Heading},
    heading_sizes::HeadingSizes,
    image_collection::ImageCollection,
    list_builder::{ListBuilder, MarkedText},
    page_item::{ItemContent, PageItem, TextItem},
    page_reader::PageReader,
    page_space::PageSpace,
    repeated_items::{ReadPage, leave_out_headers},
};

/// Reads the pages of a document, one at a time.
///
/// Headings and page headers are only known once all pages are read, so the blocks come last.
#[derive(Default)]
pub struct DocumentReader {
    /// The pages read so far.
    pages: Vec<ReadPage>,
    /// Their images.
    images: ImageCollection,
}

impl DocumentReader {
    /// Reads `page`, whose objects are `content`. A page without a usable page box has none.
    pub fn add_page(&mut self, page: &PdfPage, content: PageContent, fonts: &FontSystem) {
        let Some(space) = PageSpace::of(page) else {
            return;
        };
        let resources = page.resources.clone().unwrap_or_default();
        let reader = PageReader::new(fonts, space, &mut self.images);
        self.pages.push(ReadPage {
            space,
            items: reader.read(content, &resources),
        });
    }

    /// Finds what the texts of all pages are, and returns them as blocks. `properties` has what
    /// the pages do not tell; sizes in it are replaced.
    #[must_use]
    pub fn finish(mut self, properties: DocumentProperties) -> DocumentBlocks {
        let page_size = self.pages.first().map(|page| page.space.size);
        leave_out_headers(&mut self.pages);
        let items = self.pages.into_iter().flat_map(|page| page.items);
        let items = joined_columns(items);
        let sizes = HeadingSizes::find(items.iter().filter_map(PageItem::text));
        let mut blocks = DocumentBlocks {
            properties: DocumentProperties {
                page_size,
                text_size: sizes.text_size(),
                heading_sizes: sizes.level_sizes(),
                ..properties
            },
            blocks: into_blocks(items, &sizes),
            images: self.images.files,
            unreadable_images: self.images.unreadable,
        };
        blocks.leave_out_unused_images();
        blocks
    }
}

impl PageItem {
    /// The text, if it is one.
    fn text(&self) -> Option<&TextItem> {
        match &self.content {
            ItemContent::Text(text) => Some(text),
            _ => None,
        }
    }
}

/// Joins texts that continue in the next column or page.
fn joined_columns(items: impl Iterator<Item = PageItem>) -> Vec<PageItem> {
    let mut joined: Vec<PageItem> = Vec::new();
    for item in items {
        let before = joined.last_mut().filter(|_| item.starts_column);
        let before = before.and_then(|before| match &mut before.content {
            ItemContent::Text(text) => Some(text),
            _ => None,
        });
        match (before, item.content) {
            (Some(before), ItemContent::Text(text)) if before.continues_in(&text) => {
                before.text.append_rest(text.text);
                before.rows = before.rows.saturating_add(text.rows);
            }
            (_, content) => joined.push(PageItem { content, ..item }),
        }
    }
    joined
}

/// Turns `items` into blocks, with the headings that `sizes` tells.
fn into_blocks(items: Vec<PageItem>, sizes: &HeadingSizes) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut list = ListBuilder::default();
    for item in items {
        let text = match item.content {
            ItemContent::Text(text) => text,
            ItemContent::Table(table) => {
                list.finish(&mut blocks);
                blocks.push(Block::Table(table));
                continue;
            }
            ItemContent::Image(image) => {
                list.finish(&mut blocks);
                blocks.push(Block::Image(image));
                continue;
            }
        };
        let level = sizes.level(&text);
        if level.is_none() && text.marker.is_some() {
            list.push(MarkedText {
                start: if text.is_right_to_left {
                    -item.bounds.right
                } else {
                    item.bounds.left
                },
                text,
                starts_column: item.starts_column,
            });
            continue;
        }
        list.finish(&mut blocks);
        blocks.push(match level {
            Some(level) => Block::Heading(Heading {
                level,
                is_right_to_left: text.is_right_to_left,
                text: text.into_whole_text(),
            }),
            None => Block::Paragraph(text.into_paragraph()),
        });
    }
    list.finish(&mut blocks);
    blocks
}

impl DocumentBlocks {
    /// Leaves out the files of images that no block shows, as those of page headers.
    fn leave_out_unused_images(&mut self) {
        let mut files: Vec<_> = self.images.drain(..).map(Some).collect();
        let mut places = vec![None; files.len()];
        for block in &mut self.blocks {
            let Block::Image(shown) = block else {
                continue;
            };
            if let Some(file) = files.get_mut(shown.image).and_then(Option::take) {
                if let Some(place) = places.get_mut(shown.image) {
                    *place = Some(self.images.len());
                }
                self.images.push(file);
            }
            if let Some(place) = places.get(shown.image).copied().flatten() {
                shown.image = place;
            }
        }
    }
}
