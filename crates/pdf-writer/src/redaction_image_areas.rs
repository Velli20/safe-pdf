//! Areas of images that can show the same text as removed glyphs.
//!
//! Scanned pages often have invisible text over the picture of it, or text below the picture.
//! Removing only the glyphs would leave the picture.

use std::collections::BTreeSet;

use pdf_document_edit::edited_objects::EditedObjects;
use pdf_graphics::{ConvexArea, quad::Quad, rect::Rect};
use pdf_object_reader::ObjectReader;
use pdf_page_content::{PageObject, PageObjectKind, TextObject};

use crate::{
    redaction_removals::NodeRemovals,
    redaction_request::ContentTargets,
    redaction_sequences::MarkedPlace,
    redaction_tree::{DrawnNode, PartKind},
};

/// Finds where images can show removed text.
pub(crate) struct ImageAreas<'a> {
    /// What is removed.
    targets: ContentTargets<'a>,
    /// The marked content for which a structure element states a text to remove.
    stated: &'a BTreeSet<MarkedPlace>,
    /// Reads objects.
    reader: &'a ObjectReader<EditedObjects<'a>>,
    /// The visible glyphs removed so far, in drawing order.
    visible: Vec<ConvexArea>,
    /// The areas in which images are cleared.
    found: Vec<ConvexArea>,
}

impl<'a> ImageAreas<'a> {
    /// The areas of images on the page `page` to overwrite: those of removed texts that cannot be
    /// seen themselves, or have an image drawn over them.
    pub(crate) fn find(
        page: &DrawnNode,
        targets: ContentTargets<'a>,
        stated: &'a BTreeSet<MarkedPlace>,
        reader: &'a ObjectReader<EditedObjects<'a>>,
    ) -> Vec<ConvexArea> {
        let mut areas = Self {
            targets,
            stated,
            reader,
            visible: Vec::new(),
            found: Vec::new(),
        };
        areas.add_all(page);
        areas.found
    }

    /// Adds those of the glyphs and images that `node` draws.
    fn add_all(&mut self, node: &DrawnNode) {
        let removals = NodeRemovals::find(node, &self.targets, self.stated, self.reader);
        let mut quads = removals.text_quads(node);
        for object in &node.content.objects {
            if let Some(quads) = quads.remove(&object.id) {
                let areas = quads.iter().filter_map(ConvexArea::new);
                if object.text().is_some_and(|text| is_hidden(object, text)) {
                    self.found.extend(areas);
                } else {
                    self.visible.extend(areas);
                }
            }
            match object.kind {
                PageObjectKind::Image => self.cover(object),
                PageObjectKind::Form => {
                    let part = node.parts.get(&object.operators.start);
                    if let Some(part) = part.filter(|part| part.kind == PartKind::Form) {
                        self.add_all(&part.node);
                    }
                }
                _ => {}
            }
        }
    }

    /// Adds the areas of the glyphs that the image `object` is drawn over.
    fn cover(&mut self, object: &PageObject) {
        let image = Quad::from(Rect::UNIT_RECT).transformed(&object.transform);
        let visible = std::mem::take(&mut self.visible).into_iter();
        let (covered, visible) = visible.partition(|area| area.overlaps(&image.corners));
        self.visible = visible;
        self.found.extend::<Vec<_>>(covered);
    }
}

/// Whether nothing can be seen of `text`, which `object` is.
fn is_hidden(object: &PageObject, text: &TextObject) -> bool {
    text.rendering_mode.paint_mode().is_none() || object.bounds.is_none()
}
