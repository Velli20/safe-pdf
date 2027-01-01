//! What a page shows, in the order it is read in.

use pdf_content_stream_operators::variants::PdfOperatorVariant as Operator;
use pdf_graphics::{Bounds, rect::Rect};
use pdf_page_content::{PageContent, PageObject, PageObjectKind};
use pdf_resources::{form::FormXObject, resource::Resource, resources::Resources};
use pdf_text_engine::FontSystem;

use crate::{
    document_block::Table,
    image_collection::ImageCollection,
    page_item::{ItemContent, PageItem},
    page_space::PageSpace,
    reading_order::reading_order,
    rich_text_reader::RichTextReader,
};

/// How deep forms are read within others.
const DEEPEST_FORM: usize = 16;
/// How many forms of a page are read. Nested ones can repeat each other without limit.
const MOST_FORMS: usize = 4096;
/// The part of the page from which on an image is its background.
const BACKGROUND_SHARE: f32 = 0.8;

/// Reads the items of a page and of the forms on it.
pub(crate) struct PageReader<'a> {
    /// Loads fonts.
    fonts: &'a FontSystem,
    /// How the page is displayed.
    space: PageSpace,
    /// Where images are added.
    images: &'a mut ImageCollection,
    /// How many more forms are read.
    forms_left: usize,
    /// The parts found so far.
    parts: Vec<PagePart>,
}

/// Items below each other, which are read without a break.
struct PagePart {
    /// The items.
    items: Vec<PageItem>,
}

impl Bounds for PagePart {
    /// The displayed extent.
    fn bounds(&self) -> Option<Rect> {
        let bounds = self.items.iter().map(|item| item.bounds);
        bounds.reduce(|all, item| all.union(&item))
    }
}

impl<'a> PageReader<'a> {
    /// Starts a page displayed as `space` tells.
    pub(crate) fn new(
        fonts: &'a FontSystem,
        space: PageSpace,
        images: &'a mut ImageCollection,
    ) -> Self {
        Self {
            fonts,
            space,
            images,
            forms_left: MOST_FORMS,
            parts: Vec::new(),
        }
    }

    /// Reads `content`, which uses `resources`, and returns its items in reading order.
    pub(crate) fn read(mut self, content: PageContent, resources: &Resources) -> Vec<PageItem> {
        self.read_content(content, resources, 0);
        self.leave_out_background();
        let bounds = self.parts.iter().filter_map(Bounds::bounds);
        let bounds: Vec<_> = bounds.collect();
        let order = reading_order(&bounds, self.is_right_to_left());
        let mut parts: Vec<_> = self.parts.into_iter().map(Some).collect();
        let ordered = order.into_iter();
        ordered
            .filter_map(|index| parts.get_mut(index)?.take())
            .flat_map(|part| part.items)
            .collect()
    }

    /// Reads `content`, which is in `depth` forms.
    fn read_content(&mut self, mut content: PageContent, resources: &Resources, depth: usize) {
        // Dividing lines does not change the objects.
        let layout = content.divide_into_layout();
        for object in &content.objects {
            match object.kind {
                PageObjectKind::Image => self.read_image(object, &content, resources),
                PageObjectKind::Form => self.read_form(object, &content, resources, depth),
                _ => {}
            }
        }
        let mut reader = RichTextReader::new(&content);
        for table in &layout.tables {
            let bounds = self.space.place(&table.bounds);
            self.add(bounds, ItemContent::Table(Table::read(table, &mut reader)));
        }
        for column in &layout.columns {
            let items = column.paragraphs.iter().filter_map(|paragraph| {
                Some(PageItem {
                    bounds: self.space.place(&paragraph.bounds),
                    content: ItemContent::Text(reader.read(paragraph)?),
                    starts_column: false,
                })
            });
            let items: Vec<_> = items.collect();
            self.add_column(items);
        }
    }

    /// Adds an item that is a part of its own.
    fn add(&mut self, bounds: Rect, content: ItemContent) {
        self.parts.push(PagePart {
            items: vec![PageItem {
                bounds,
                content,
                starts_column: true,
            }],
        });
    }

    /// Adds the paragraphs of a column, divided where a table or image is between them.
    fn add_column(&mut self, items: Vec<PageItem>) {
        let middle = |area: &Rect| f32::midpoint(area.top, area.bottom);
        let others = self.parts.iter().filter(|part| {
            let mut items = part.items.iter();
            items.any(|item| !matches!(item.content, ItemContent::Text(_)))
        });
        let others: Vec<Rect> = others.filter_map(Bounds::bounds).collect();
        let is_divided = |item: &PageItem, next: &PageItem| {
            others.iter().any(|other| {
                let overlaps = other.left < item.bounds.right && item.bounds.left < other.right;
                let place = middle(other);
                overlaps && middle(&item.bounds) < place && place < middle(&next.bounds)
            })
        };
        let mut parts: Vec<PagePart> = Vec::new();
        for mut item in items {
            let part = parts.last_mut().filter(|part| {
                let last = part.items.last();
                last.is_some_and(|last| !is_divided(last, &item))
            });
            match part {
                Some(part) => part.items.push(item),
                None => {
                    item.starts_column = true;
                    parts.push(PagePart { items: vec![item] });
                }
            }
        }
        self.parts.append(&mut parts);
    }

    /// Adds the image that `object` shows.
    fn read_image(&mut self, object: &PageObject, content: &PageContent, resources: &Resources) {
        let Some(bounds) = object.bounds else {
            return;
        };
        let image = self.images.add(object, content, resources, &self.space);
        if let Some(image) = image {
            self.add(self.space.place(&bounds), ItemContent::Image(image));
        }
    }

    /// Reads the form that `object` paints.
    fn read_form(
        &mut self,
        object: &PageObject,
        content: &PageContent,
        resources: &Resources,
        depth: usize,
    ) {
        if self.forms_left == 0 || depth >= DEEPEST_FORM {
            return;
        }
        self.forms_left = self.forms_left.saturating_sub(1);
        let operator = content.stream.operators.get(object.operators.start);
        let Some(Operator::InvokeXObject { name }) = operator else {
            return;
        };
        let Some(resource) = resources.xobject(name) else {
            return;
        };
        let Resource::Form(form) = resource.as_ref() else {
            return;
        };
        let Ok(form) = form.get() else {
            return;
        };
        // The bounds are those of the box of the form inside the clip.
        if form.attributes.bbox.is_some() && object.bounds.is_none() {
            return;
        }
        let own = form.resources.as_ref().and_then(|own| own.get().ok());
        let resources = own.as_deref().unwrap_or(resources);
        let form = FormXObject {
            attributes: form.attributes,
            resources: form.resources.clone(),
            content_stream: form.content_stream.clone(),
        };
        let inner = content.read_form(object, form, resources, self.fonts);
        self.read_content(inner, resources, depth.saturating_add(1));
    }

    /// Leaves out images that cover a page with text.
    fn leave_out_background(&mut self) {
        let has_text = self.parts.iter().any(|part| {
            let mut items = part.items.iter();
            items.any(|item| !matches!(item.content, ItemContent::Image(_)))
        });
        if !has_text {
            return;
        }
        let page = self.space.size.width * self.space.size.height;
        self.parts.retain(|part| match part.items.as_slice() {
            [item] if matches!(item.content, ItemContent::Image(_)) => {
                item.bounds.width() * item.bounds.height() < BACKGROUND_SHARE * page
            }
            _ => true,
        });
    }

    /// Whether most paragraphs are read from right to left.
    fn is_right_to_left(&self) -> bool {
        let items = self.parts.iter().flat_map(|part| &part.items);
        let (mut all, mut right_to_left) = (0_usize, 0_usize);
        for item in items {
            if let ItemContent::Text(text) = &item.content {
                all = all.saturating_add(1);
                right_to_left = right_to_left.saturating_add(usize::from(text.is_right_to_left));
            }
        }
        right_to_left.saturating_mul(2) > all
    }
}
