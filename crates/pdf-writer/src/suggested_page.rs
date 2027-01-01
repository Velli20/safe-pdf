//! What the content of one page seems to be.

use std::collections::{BTreeMap, BTreeSet};

use num_traits::ToPrimitive;
use pdf_annotation_core::NativeAnnotation;
use pdf_document::page::PdfPage;
use pdf_graphics::rect::Rect;
use pdf_object_reader::object_id::ObjectId;
use pdf_page_content::{
    ListMarker, PageContent, PageObject, PageObjectId, PageObjectKind, TextColumn, TextParagraph,
};
use pdf_structure::{HeaderScope, ListNumbering, StructureRole};

use crate::{
    page_marks::PageMarks,
    suggested_table::{FoundCell, FoundTable},
    tag_suggestion::{SuggestedContent, SuggestedElement},
};

/// An element of a page, with what the document as a whole decides about it.
pub(crate) struct DraftBlock {
    /// The element.
    pub(crate) element: SuggestedElement,
    /// The text, for a paragraph.
    pub(crate) text: Option<BlockText>,
}

/// The text of a paragraph.
pub(crate) struct BlockText {
    /// The characters.
    pub(crate) text: String,
    /// The font size that most of them have, in points.
    pub(crate) size: f32,
    /// The number of rows.
    pub(crate) rows: usize,
}

/// What a page seems to consist of.
pub(crate) struct DraftPage {
    /// The index of the page.
    pub(crate) index: usize,
    /// The visible part of the page.
    pub(crate) visible: Option<Rect>,
    /// The elements, in reading order.
    pub(crate) blocks: Vec<DraftBlock>,
    /// The objects that are decoration.
    pub(crate) artifacts: Vec<PageObjectId>,
}

/// An annotation that is not tagged.
struct FreeAnnotation {
    /// The object.
    object: ObjectId,
    /// What element it belongs in.
    role: StructureRole,
    /// Where it is.
    bounds: Option<Rect>,
}

/// Blocks below each other.
struct DraftColumn {
    /// The extent.
    bounds: Rect,
    /// The blocks, from top to bottom.
    blocks: Vec<DraftBlock>,
}

/// Divides a page into blocks.
struct PageDivider<'a> {
    /// The index of the page.
    index: usize,
    /// What it draws.
    content: &'a PageContent,
    /// The objects that belong to nothing yet.
    free: BTreeSet<PageObjectId>,
    /// The links that belong to nothing yet, by their place in the page.
    links: BTreeMap<usize, FreeAnnotation>,
}

impl DraftPage {
    /// Divides the unmarked objects of `marks`, which are those of `page`, the one at `index`, and
    /// its `annotations`, which are not tagged.
    pub(crate) fn divide(
        index: usize,
        marks: &PageMarks,
        page: &PdfPage,
        annotations: &[ObjectId],
    ) -> Self {
        let (links, others): (Vec<_>, Vec<_>) = annotations
            .iter()
            .filter_map(|object| FreeAnnotation::find(*object, page))
            .partition(|annotation| annotation.role == StructureRole::Link);
        let mut divider = PageDivider {
            index,
            content: &marks.content,
            free: marks.unmarked().map(|object| object.id).collect(),
            links: links.into_iter().enumerate().collect(),
        };
        let mut artifacts = divider.take_decoration();
        let mut columns = divider.take_text();
        for drawing in divider.take_drawings() {
            DraftColumn::insert(&mut columns, drawing);
        }
        let mut blocks: Vec<_> = columns
            .into_iter()
            .flat_map(|column| column.blocks)
            .collect();
        let links = std::mem::take(&mut divider.links).into_values();
        for annotation in links.chain(others) {
            let content = vec![SuggestedContent::Annotation(annotation.object)];
            blocks.push(DraftBlock {
                element: SuggestedElement {
                    bounds: annotation.bounds,
                    ..divider.element(annotation.role, content)
                },
                text: None,
            });
        }
        artifacts.extend(divider.free);
        Self {
            index,
            visible: page.page_bounds(None).map(|visible| *visible.bounds()),
            blocks,
            artifacts,
        }
    }
}

impl FreeAnnotation {
    /// Reads the annotation `object` of `page`; `None` for one that is not read out.
    fn find(object: ObjectId, page: &PdfPage) -> Option<Self> {
        let mut annotations = page.annotations.iter().flatten();
        let source = annotations.find(|source| source.object_number == Some(object.number))?;
        let role = match &source.kind {
            NativeAnnotation::Popup(_) => return None,
            NativeAnnotation::Link(_) => StructureRole::Link,
            NativeAnnotation::Widget(_) => StructureRole::Form,
            _ => StructureRole::Annotation,
        };
        Some(Self {
            object,
            role,
            bounds: source.rect.map(|bounds| bounds.normalized()),
        })
    }
}

impl DraftColumn {
    /// Puts `block` into the one of `columns` that it is in line with, above what is below it.
    fn insert(columns: &mut Vec<Self>, block: DraftBlock) {
        let Some(bounds) = block.element.bounds else {
            return;
        };
        let overlap = |column: &Self| {
            let left = column.bounds.left.max(bounds.left);
            column.bounds.right.min(bounds.right) - left
        };
        let widest = columns
            .iter_mut()
            .max_by(|one, other| overlap(one).total_cmp(&overlap(other)));
        let Some(column) = widest.filter(|column| overlap(column) > 0.0) else {
            columns.push(Self {
                bounds,
                blocks: vec![block],
            });
            return;
        };
        let is_below = |other: &DraftBlock| {
            let other = other.element.bounds;
            other.is_some_and(|other| other.top + other.bottom < bounds.top + bounds.bottom)
        };
        let place = column.blocks.iter().position(is_below);
        let place = place.unwrap_or(column.blocks.len());
        column.blocks.insert(place, block);
    }
}

impl PageDivider<'_> {
    /// An element of the page that is a `role` and holds `content`.
    fn element(&self, role: StructureRole, content: Vec<SuggestedContent>) -> SuggestedElement {
        let mut element = SuggestedElement {
            role,
            page: self.index,
            bounds: None,
            alternative_text: None,
            content,
        };
        let objects = element.objects().into_iter();
        let extents = objects.filter_map(|id| self.content.object(id)?.bounds);
        element.bounds = extents.reduce(|all, extent| all.union(&extent));
        element
    }

    /// The objects that are free.
    fn free_objects(&self) -> impl Iterator<Item = &PageObject> {
        let objects = self.content.objects.iter();
        objects.filter(|object| self.free.contains(&object.id))
    }

    /// Takes rules, backgrounds and what cannot be seen.
    fn take_decoration(&mut self) -> Vec<PageObjectId> {
        let decoration = self.free_objects().filter(|object| {
            let is_shape = matches!(
                object.kind,
                PageObjectKind::Path(_) | PageObjectKind::Shading
            );
            is_shape || object.bounds.is_none()
        });
        let decoration: Vec<_> = decoration.map(|object| object.id).collect();
        for object in &decoration {
            self.free.remove(object);
        }
        decoration
    }

    /// Takes the text, divided into columns.
    fn take_text(&mut self) -> Vec<DraftColumn> {
        let tables: Vec<_> = FoundTable::find_all(self.free_objects())
            .into_iter()
            .filter_map(|table| self.table(&table))
            .collect();
        let found = self.content.text_columns();
        let mut columns: Vec<_> = found.iter().map(|column| self.column(column)).collect();
        for table in tables {
            DraftColumn::insert(&mut columns, table);
        }
        columns
    }

    /// Takes images and forms.
    fn take_drawings(&mut self) -> Vec<DraftBlock> {
        let drawings = self.free_objects().filter_map(|object| {
            let role = match object.kind {
                PageObjectKind::Image => StructureRole::Figure,
                // It can hold anything, and is tagged as a whole.
                PageObjectKind::Form => StructureRole::Division,
                _ => return None,
            };
            Some((object.id, role))
        });
        let drawings: BTreeMap<_, _> = drawings.collect();
        let mut blocks = Vec::new();
        for (object, role) in drawings {
            self.free.remove(&object);
            let content = vec![SuggestedContent::Objects(vec![object])];
            blocks.push(DraftBlock {
                element: self.element(role, content),
                text: None,
            });
        }
        blocks
    }

    /// Takes the objects of `table`.
    fn table(&mut self, table: &FoundTable) -> Option<DraftBlock> {
        let mut rows = Vec::new();
        for (index, row) in table.rows.iter().enumerate() {
            let role = match index {
                0 => StructureRole::TableHeader(HeaderScope::Column),
                _ => StructureRole::TableData,
            };
            let cells = row.cells.iter().map(|cell| self.cell(cell, &role));
            let cells = cells.map(SuggestedContent::Element).collect();
            let row = self.element(StructureRole::TableRow, cells);
            rows.push(SuggestedContent::Element(row));
        }
        Some(DraftBlock {
            element: SuggestedElement {
                bounds: Some(table.bounds()?),
                ..self.element(StructureRole::Table, rows)
            },
            text: None,
        })
    }

    /// Takes the objects of `cell`, which is a `role`.
    fn cell(&mut self, cell: &FoundCell, role: &StructureRole) -> SuggestedElement {
        let content = self.take_objects(&cell.objects);
        self.element(role.clone(), content)
    }

    /// Takes the paragraphs and lists of `column`.
    fn column(&mut self, column: &TextColumn) -> DraftColumn {
        let mut blocks = Vec::new();
        let groups = column
            .paragraphs
            .chunk_by(|found, next| found.continues_list_with(next));
        for group in groups {
            let first = group.first();
            if first.is_some_and(|first| first.is_list(group.len())) {
                blocks.extend(self.list(group));
            } else {
                blocks.extend(group.iter().filter_map(|found| self.paragraph(found)));
            }
        }
        DraftColumn {
            bounds: column.bounds,
            blocks,
        }
    }

    /// The objects of `paragraph` that are free, in the order of its rows.
    fn paragraph_objects(&self, paragraph: &TextParagraph) -> Vec<PageObjectId> {
        let lines = paragraph.rows.iter().flatten();
        let lines = lines.filter_map(|line| self.content.lines.get(*line));
        let objects = lines.flat_map(|line| &line.objects).copied();
        objects
            .filter(|object| self.free.contains(object))
            .collect()
    }

    /// Takes `paragraph`, unless its objects are in something else.
    fn paragraph(&mut self, paragraph: &TextParagraph) -> Option<DraftBlock> {
        let objects = self.paragraph_objects(paragraph);
        let text = self.block_text(paragraph, &objects);
        let content = self.take_objects(&objects);
        if content.is_empty() {
            return None;
        }
        Some(DraftBlock {
            element: self.element(StructureRole::Paragraph, content),
            text: Some(text),
        })
    }

    /// The text of `paragraph`, which consists of `objects`.
    fn block_text(&self, paragraph: &TextParagraph, objects: &[PageObjectId]) -> BlockText {
        let lines = paragraph.rows.iter().flatten();
        let lines = lines.filter_map(|line| self.content.lines.get(*line));
        let text: Vec<_> = lines.map(|line| line.text()).collect();
        let mut sizes = FontSizes::default();
        for object in objects {
            if let Some(object) = self.content.object(*object) {
                sizes.add(object);
            }
        }
        BlockText {
            text: text.join(" "),
            size: sizes.most_common().unwrap_or_default(),
            rows: paragraph.rows.len(),
        }
    }

    /// Takes the list whose items are `paragraphs`.
    fn list(&mut self, paragraphs: &[TextParagraph]) -> Option<DraftBlock> {
        let markers = paragraphs.iter().filter_map(|item| item.marker.as_ref());
        let numbering = markers.map(ListMarker::numbering).next();
        let numbering = numbering.unwrap_or_default();
        let items: Vec<_> = paragraphs
            .iter()
            .filter_map(|item| self.list_item(item, numbering))
            .map(SuggestedContent::Element)
            .collect();
        if items.is_empty() {
            return None;
        }
        Some(DraftBlock {
            element: self.element(StructureRole::List(numbering), items),
            text: None,
        })
    }

    /// Takes the item of a list with this `numbering` that `paragraph` is. A label that is drawn
    /// together with other text, or cannot be told to be numbered, stays part of the text.
    fn list_item(
        &mut self,
        paragraph: &TextParagraph,
        numbering: ListNumbering,
    ) -> Option<SuggestedElement> {
        let label = match &paragraph.marker {
            Some(marker) if numbering != ListNumbering::None => self.label_objects(marker),
            _ => Vec::new(),
        };
        let label = self.take_objects(&label);
        let body = self.paragraph_objects(paragraph);
        let body = self.take_objects(&body);
        if body.is_empty() && label.is_empty() {
            return None;
        }
        let mut parts = Vec::new();
        if !label.is_empty() {
            parts.push(self.element(StructureRole::ListLabel, label));
        }
        parts.push(self.element(StructureRole::ListBody, body));
        let parts = parts.into_iter().map(SuggestedContent::Element).collect();
        Some(self.element(StructureRole::ListItem, parts))
    }

    /// The free objects that only draw `marker`.
    fn label_objects(&self, marker: &ListMarker) -> Vec<PageObjectId> {
        let Some(line) = self.content.lines.get(marker.span.line) else {
            return Vec::new();
        };
        let (mut label, mut others) = (BTreeSet::new(), BTreeSet::new());
        for (index, character) in line.characters.iter().enumerate() {
            let Some(glyph) = character.glyph else {
                continue;
            };
            if marker.span.characters.contains(&index) {
                label.insert(glyph.object);
            } else if !character.character.is_whitespace() {
                others.insert(glyph.object);
            }
        }
        let only_label = label.difference(&others).copied();
        only_label
            .filter(|object| self.free.contains(object))
            .collect()
    }

    /// Takes those of `objects` that are free, in this order. Text within a link gets into an
    /// element with it.
    fn take_objects(&mut self, objects: &[PageObjectId]) -> Vec<SuggestedContent> {
        let mut content: Vec<SuggestedContent> = Vec::new();
        let mut open_link: Option<Rect> = None;
        for object in objects {
            if !self.free.remove(object) {
                continue;
            }
            let center = self.center(*object);
            let is_in = |area: Option<Rect>| {
                let inside = center.zip(area);
                inside.is_some_and(|((x, y), area)| area.contains_point(x, y))
            };
            if let Some(SuggestedContent::Element(link)) = content.last_mut()
                && is_in(open_link)
            {
                link.content
                    .insert(0, SuggestedContent::Objects(vec![*object]));
                continue;
            }
            open_link = None;
            let mut links = self.links.iter();
            let found = links
                .find(|(_, link)| is_in(link.bounds))
                .map(|(key, _)| *key);
            if let Some(link) = found.and_then(|found| self.links.remove(&found)) {
                open_link = link.bounds;
                let parts = vec![
                    SuggestedContent::Objects(vec![*object]),
                    SuggestedContent::Annotation(link.object),
                ];
                let element = self.element(StructureRole::Link, parts);
                content.push(SuggestedContent::Element(element));
                continue;
            }
            match content.last_mut() {
                // Objects of one part are read in the order they are drawn in.
                Some(SuggestedContent::Objects(part)) if part.last() < Some(object) => {
                    part.push(*object);
                }
                _ => content.push(SuggestedContent::Objects(vec![*object])),
            }
        }
        for part in &mut content {
            if let SuggestedContent::Element(link) = part {
                let annotation = link.content.pop();
                link.content.reverse();
                link.content.extend(annotation);
                *link = SuggestedElement {
                    bounds: self
                        .element(StructureRole::Link, link.content.clone())
                        .bounds,
                    ..link.clone()
                };
            }
        }
        content
    }

    /// The center of `object`.
    fn center(&self, object: PageObjectId) -> Option<(f32, f32)> {
        let bounds = self.content.object(object)?.bounds?;
        Some((
            (bounds.left + bounds.right) / 2.0,
            (bounds.top + bounds.bottom) / 2.0,
        ))
    }
}

/// How many characters have each font size.
#[derive(Default)]
pub(crate) struct FontSizes {
    /// The numbers of characters, by the size in halves of a point.
    counts: BTreeMap<u32, usize>,
}

impl FontSizes {
    /// Adds the characters of `object`.
    fn add(&mut self, object: &PageObject) {
        let (Some(text), Some(size)) = (object.text(), object.font_size()) else {
            return;
        };
        let visible = text.glyphs.iter().filter(|glyph| glyph.is_visible());
        self.add_characters(size, visible.count());
    }

    /// Adds `count` characters of the size `size`.
    pub(crate) fn add_characters(&mut self, size: f32, count: usize) {
        if let Some(halves) = (size * 2.0).round().to_u32() {
            let known = self.counts.entry(halves).or_default();
            *known = known.saturating_add(count);
        }
    }

    /// The size that most characters have.
    pub(crate) fn most_common(&self) -> Option<f32> {
        let (halves, _) = self.counts.iter().max_by_key(|(_, count)| **count)?;
        Some(halves.to_f32()? / 2.0)
    }
}
