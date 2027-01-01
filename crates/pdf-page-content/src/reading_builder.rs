//! Puts the content of a page in the order it is read.

use std::collections::{HashMap, HashSet};

use pdf_document::page::PdfPage;
use pdf_graphics::rect::Rect;
use pdf_object_reader::object_id::ObjectId;
use pdf_structure::{
    DocumentStructure, StructureContent, StructureElement, StructureElementId, StructureRole,
    TaggedContent,
};

use crate::{
    page_object::PageObjectKind,
    page_reading::{
        PageReading, ReadingAnnotation, ReadingContent, ReadingImage, ReadingNode, ReadingOrigin,
        ReadingText,
    },
    paragraph_text::RowBreak,
    reading_detector::ReadingDetector,
    reading_objects::{ObjectGroup, ReadingObjects},
    reading_text::{PieceReader, TextPiece},
};

/// Something on a page that has no content of its own.
pub(crate) enum ReadingLeaf {
    /// Text of one line.
    Text(TextPiece),
    /// An image.
    Image(ReadingImage),
    /// A shape that an alternative text describes.
    Shape(Rect),
}

/// A leaf with what it belongs to.
struct OwnedLeaf {
    /// The place among the objects of the page.
    order: usize,
    /// The element that says so, and as what of its content.
    owner: TaggedContent,
    /// The leaf.
    leaf: ReadingLeaf,
}

/// Builds the nodes of a page from the elements of its document.
pub(crate) struct ReadingBuilder<'a> {
    /// The page.
    page: &'a PdfPage,
    /// The structure of the document.
    structure: &'a DocumentStructure,
    /// What each content of the elements consists of, in drawing order.
    leaves: HashMap<StructureContent, Vec<ReadingLeaf>>,
    /// The content that elements have without listing it.
    unlisted: HashMap<StructureElementId, Vec<StructureContent>>,
    /// The elements with something on the page, and those around them.
    present: HashSet<StructureElementId>,
    /// What belongs to no element.
    untagged: ObjectGroup,
}

impl<'a> ReadingBuilder<'a> {
    /// Starts with `objects`, those of `page`.
    pub(crate) fn new(
        page: &'a PdfPage,
        structure: &'a DocumentStructure,
        objects: ReadingObjects,
    ) -> Self {
        let mut builder = Self {
            page,
            structure,
            leaves: HashMap::new(),
            unlisted: HashMap::new(),
            present: HashSet::new(),
            untagged: objects.untagged,
        };
        let mut listed = HashSet::new();
        for tagged in page
            .object_id
            .map_or(&[][..], |id| structure.page_contents(id))
        {
            listed.insert(tagged.content);
            builder.add_present(tagged.element);
        }
        for OwnedLeaf { owner, leaf, .. } in objects.tagged.into_leaves() {
            if listed.insert(owner.content) {
                builder.add_present(owner.element);
                let unlisted = builder.unlisted.entry(owner.element).or_default();
                unlisted.push(owner.content);
            }
            builder.leaves.entry(owner.content).or_default().push(leaf);
        }
        builder
    }

    /// Notes that `element` and those around it have something on the page.
    fn add_present(&mut self, element: StructureElementId) {
        for element in self.structure.ancestry(element) {
            if !self.present.insert(element) {
                break;
            }
        }
    }

    /// Builds the nodes.
    pub(crate) fn build(mut self) -> PageReading {
        let roots = self.structure.tree.roots().iter();
        let mut flow = TextFlow::default();
        let mut nodes: Vec<_> = roots
            .filter_map(|element| self.build_present(*element, &mut flow))
            .collect();
        let origin = if self.structure.is_tagged() {
            ReadingOrigin::Untagged
        } else {
            ReadingOrigin::Detected
        };
        nodes.extend(ReadingDetector::new(self.untagged, origin).detect());
        PageReading { nodes }
    }

    /// The node of `element`, if it has something on the page to read out. `flow` is the text
    /// before it.
    fn build_present(
        &mut self,
        element: StructureElementId,
        flow: &mut TextFlow,
    ) -> Option<ReadingNode> {
        if !self.present.contains(&element) {
            return None;
        }
        let node = self.build_node(element, flow)?;
        let is_cell = node.role.standard().is_cell();
        let is_read = is_cell || !node.content.is_empty() || node.replacement().is_some();
        is_read.then_some(node)
    }

    /// The node of `element`, unless it is an artifact.
    fn build_node(&mut self, id: StructureElementId, flow: &mut TextFlow) -> Option<ReadingNode> {
        let element = self.structure.element(id)?;
        if *element.role.standard() == StructureRole::Artifact {
            return None;
        }
        let is_inline = element.role.is_inline();
        if !is_inline {
            flow.end_block();
        }
        let mut content = Vec::new();
        let unlisted = self.unlisted.remove(&id).unwrap_or_default();
        for item in element.content().iter().chain(&unlisted) {
            self.add_content(element, *item, &mut content, flow);
        }
        if !is_inline {
            flow.end_block();
        }
        let first_page = self.structure.first_page(id);
        Some(ReadingNode {
            role: element.role.clone(),
            origin: ReadingOrigin::Tagged(id),
            alternative_text: element.alternative_text.clone(),
            actual_text: element.actual_text.clone(),
            expansion: element.expansion.clone(),
            language: element.language.clone(),
            cell_span: element.cell_span,
            is_continued: first_page.is_some() && first_page != self.page.object_id,
            content,
        })
    }

    /// Appends what `item`, which `element` lists, has on the page to `content`.
    fn add_content(
        &mut self,
        element: &StructureElement,
        item: StructureContent,
        content: &mut Vec<ReadingContent>,
        flow: &mut TextFlow,
    ) {
        match item {
            StructureContent::Element(child) => {
                let node = if self.is_empty_cell(element, child) {
                    self.build_node(child, flow)
                } else {
                    self.build_present(child, flow)
                };
                content.extend(node.map(ReadingContent::Node));
            }
            StructureContent::Marked(_) | StructureContent::ExternalObject { .. } => {
                for leaf in self.leaves.remove(&item).unwrap_or_default() {
                    flow.add(leaf, content);
                }
            }
            StructureContent::Annotation { annotation, page } => {
                if Some(page) == self.page.object_id {
                    content.push(ReadingContent::Annotation(self.annotation(annotation)));
                }
            }
        }
    }

    /// Whether `child` is a cell of the row `element` without content on any page. Without it,
    /// the cells after it would seem to be in another column.
    fn is_empty_cell(&self, element: &StructureElement, child: StructureElementId) -> bool {
        *element.role.standard() == StructureRole::TableRow
            && !self.present.contains(&child)
            && self.structure.first_page(child).is_none()
    }

    /// The annotation `object` of the page.
    fn annotation(&self, object: ObjectId) -> ReadingAnnotation {
        let mut annotations = self.page.annotations.iter().flatten();
        let source = annotations.find(|source| source.object_number == Some(object.number));
        let bounds = source.and_then(|source| source.rect);
        ReadingAnnotation {
            object,
            bounds: bounds.map(|bounds| bounds.normalized()),
        }
    }
}

impl ObjectGroup {
    /// The images and shapes, with their places among the objects of the page.
    pub(crate) fn drawings(&self) -> Vec<Drawing> {
        let objects = self.objects.iter().zip(&self.details);
        let drawings = objects.filter_map(|(object, details)| {
            let bounds = object.bounds?;
            let leaf = match object.kind {
                PageObjectKind::Text(_) => return None,
                PageObjectKind::Image => ReadingLeaf::Image(ReadingImage {
                    bounds,
                    alternative_text: details.replacement.as_ref().map(|by| by.text.clone()),
                }),
                _ => ReadingLeaf::Shape(bounds),
            };
            Some(Drawing {
                order: details.order,
                owner: details.owner,
                leaf,
            })
        });
        drawings.collect()
    }

    /// Everything that belongs to elements, in drawing order.
    fn into_leaves(self) -> Vec<OwnedLeaf> {
        let drawings = self.drawings().into_iter().filter_map(|drawing| {
            Some(OwnedLeaf {
                order: drawing.order,
                owner: drawing.owner?,
                leaf: drawing.leaf,
            })
        });
        let pieces = PieceReader::new(self).all_pieces().into_iter();
        let pieces = pieces.filter_map(|piece| {
            Some(OwnedLeaf {
                order: piece.order,
                owner: piece.owner?,
                leaf: ReadingLeaf::Text(piece),
            })
        });
        let mut leaves: Vec<_> = pieces.chain(drawings).collect();
        leaves.sort_by_key(|leaf| leaf.order);
        leaves
    }
}

/// An image or shape of a page.
pub(crate) struct Drawing {
    /// The place among the objects of the page.
    pub(crate) order: usize,
    /// The content of an element that it belongs to.
    owner: Option<TaggedContent>,
    /// What it is.
    pub(crate) leaf: ReadingLeaf,
}

/// The text of a block so far, which tells how more is joined to it.
#[derive(Default)]
pub(crate) struct TextFlow {
    /// The last character.
    last: Option<char>,
    /// Whether the line ended after it.
    ends_line: bool,
}

impl TextFlow {
    /// Ends the block, so that what follows is not joined to it.
    fn end_block(&mut self) {
        *self = Self::default();
    }

    /// Appends `leaf` to `content`.
    pub(crate) fn add(&mut self, leaf: ReadingLeaf, content: &mut Vec<ReadingContent>) {
        match leaf {
            ReadingLeaf::Text(piece) => self.add_text(piece, content),
            ReadingLeaf::Image(image) => content.push(ReadingContent::Image(image)),
            ReadingLeaf::Shape(extent) => match content.last_mut() {
                Some(ReadingContent::Shapes(shapes)) => *shapes = shapes.union(&extent),
                _ => content.push(ReadingContent::Shapes(extent)),
            },
        }
    }

    /// Appends `piece` to `content`, and to the text before it if nothing tells them apart.
    fn add_text(&mut self, piece: TextPiece, content: &mut Vec<ReadingContent>) {
        let mut text = piece.text;
        if let Some(next) = text.chars().next() {
            if self.needs_space_before(next) {
                text.insert(0, ' ');
            }
            self.last = text.chars().next_back();
        }
        self.ends_line = piece.ends_line || (self.ends_line && text.is_empty());
        if piece.continues_word {
            self.ends_line = false;
        }
        match content.last_mut() {
            Some(ReadingContent::Text(before)) if before.properties == piece.properties => {
                before.text.push_str(&text);
                before.areas.extend(piece.area);
            }
            _ => content.push(ReadingContent::Text(ReadingText {
                text,
                areas: piece.area.into_iter().collect(),
                properties: piece.properties,
            })),
        }
    }

    /// Whether the text so far and `next` are on different lines with a space between them.
    fn needs_space_before(&self, next: char) -> bool {
        if !self.ends_line || next.is_whitespace() {
            return false;
        }
        let Some(last) = self.last.filter(|last| !last.is_whitespace()) else {
            return false;
        };
        let row_break = RowBreak {
            last: Some(last),
            next: Some(next),
        };
        row_break.needs_space()
    }
}
