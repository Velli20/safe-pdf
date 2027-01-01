//! What a page shows, in the order it is read in.

use pdf_graphics::{Bounds, rect::Rect};
use pdf_page_content::{PageContent, PageLayout, PageObject, PageObjectKind};
use pdf_resources::resources::Resources;

use crate::{
    document_block::Table,
    image_collection::ImageCollection,
    page_item::{ItemContent, PageItem},
    page_space::PageSpace,
    reading_order::reading_order,
    rich_text_reader::RichTextReader,
};

/// The part of the page from which on an image is its background.
const BACKGROUND_SHARE: f32 = 0.8;

/// Reads the items of a page and of the forms on it.
pub(crate) struct PageReader<'a> {
    /// How the page is displayed.
    space: PageSpace,
    /// Where images are added.
    images: &'a mut ImageCollection,
    /// The tables and images.
    figures: Vec<PageItem>,
    /// The paragraphs of each column.
    columns: Vec<Vec<PageItem>>,
}

impl<'a> PageReader<'a> {
    /// Starts a page displayed as `space` tells.
    pub(crate) fn new(space: PageSpace, images: &'a mut ImageCollection) -> Self {
        Self {
            space,
            images,
            figures: Vec::new(),
            columns: Vec::new(),
        }
    }

    /// Adds the items of `content`, that of the page or of a form on it, which uses `resources`.
    pub(crate) fn add(&mut self, content: PageContent, resources: &Resources) {
        let PageLayout {
            content,
            tables,
            columns,
        } = content.into_layout();
        for object in &content.objects {
            if let PageObjectKind::Image = object.kind {
                self.add_image(object, &content, resources);
            }
        }
        let mut reader = RichTextReader::new(&content);
        for table in &tables {
            self.figures.push(PageItem {
                bounds: self.space.place(&table.bounds),
                content: ItemContent::Table(Table::read(table, &mut reader)),
                starts_column: true,
            });
        }
        for column in &columns {
            let items = column.paragraphs.iter().filter_map(|paragraph| {
                Some(PageItem {
                    bounds: self.space.place(&paragraph.bounds),
                    content: ItemContent::Text(reader.read(paragraph)?),
                    starts_column: false,
                })
            });
            self.columns.push(items.collect());
        }
    }

    /// Adds the image that `object` shows.
    fn add_image(&mut self, object: &PageObject, content: &PageContent, resources: &Resources) {
        let Some(bounds) = object.bounds else {
            return;
        };
        let image = self.images.add(object, content, resources, &self.space);
        self.figures.extend(image.map(|image| PageItem {
            bounds: self.space.place(&bounds),
            content: ItemContent::Image(image),
            starts_column: true,
        }));
    }

    /// Returns the items in reading order.
    pub(crate) fn finish(mut self) -> Vec<PageItem> {
        let is_right_to_left = self.is_right_to_left();
        let mut parts: Vec<Vec<PageItem>> = Vec::new();
        for column in std::mem::take(&mut self.columns) {
            self.divide_column(column, &mut parts);
        }
        self.leave_out_background(!parts.is_empty());
        parts.extend(self.figures.into_iter().map(|figure| vec![figure]));

        let bounds: Vec<Rect> = parts.iter().filter_map(|part| part.bounds()).collect();
        let order = reading_order(&bounds, is_right_to_left).into_iter();
        order
            .filter_map(|index| parts.get_mut(index).map(std::mem::take))
            .flatten()
            .collect()
    }

    /// Appends the paragraphs of a column to `parts`, divided where a table or image is between
    /// them.
    fn divide_column(&self, column: Vec<PageItem>, parts: &mut Vec<Vec<PageItem>>) {
        let is_divided = |item: &PageItem, next: &PageItem| {
            self.figures.iter().any(|figure| {
                let other = &figure.bounds;
                let overlaps = other.left < item.bounds.right && item.bounds.left < other.right;
                let place = other.center().y;
                overlaps && item.bounds.center().y < place && place < next.bounds.center().y
            })
        };
        let mut part: Vec<PageItem> = Vec::new();
        for mut item in column {
            if part.last().is_some_and(|last| is_divided(last, &item)) {
                parts.push(std::mem::take(&mut part));
            }
            item.starts_column = part.is_empty();
            part.push(item);
        }
        if !part.is_empty() {
            parts.push(part);
        }
    }

    /// Leaves out images that cover a page with text or tables.
    fn leave_out_background(&mut self, has_text: bool) {
        let is_image = |item: &PageItem| matches!(item.content, ItemContent::Image(_));
        if !has_text && self.figures.iter().all(is_image) {
            return;
        }
        let page = self.space.size.width * self.space.size.height;
        self.figures.retain(|item| {
            let area = item.bounds.width() * item.bounds.height();
            !is_image(item) || area < BACKGROUND_SHARE * page
        });
    }

    /// Whether most paragraphs are read from right to left.
    fn is_right_to_left(&self) -> bool {
        let texts = || self.columns.iter().flatten().filter_map(PageItem::text);
        let right_to_left = texts()
            .filter(|text| text.paragraph.is_right_to_left)
            .count();
        right_to_left.saturating_mul(2) > texts().count()
    }
}
