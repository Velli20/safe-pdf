//! Which objects and glyphs of a content stream are removed.

use std::collections::{BTreeMap, BTreeSet};

use pdf_content_stream_operators::variants::PdfOperatorVariant;
use pdf_document_edit::edited_objects::EditedObjects;
use pdf_font::PdfFontSpec;
use pdf_graphics::{ConvexArea, quad::Quad};
use pdf_object_reader::ObjectReader;
use pdf_page_content::{GlyphPosition, PageObject, PageObjectId, TextObject};

use crate::{
    redaction_paint::PaintCheck,
    redaction_report::RedactionProblem,
    redaction_request::{ContentTargets, covered_quad},
    redaction_sequences::{MarkedPlace, MarkedSequence},
    redaction_tree::DrawnNode,
};

/// Why a glyph is removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RemovalCause {
    /// It is at least partly in an area.
    Area,
    /// It shows some of a text.
    Text,
}

/// What is removed from a content stream, apart from paths and images that are cut.
pub(crate) struct NodeRemovals {
    /// The glyphs.
    pub(crate) glyphs: BTreeMap<GlyphPosition, RemovalCause>,
    /// The objects that are removed as a whole, since what they belong to stands for a text.
    pub(crate) objects: BTreeSet<PageObjectId>,
    /// The marked content of the stream.
    pub(crate) sequences: Vec<MarkedSequence>,
    /// What cannot be removed.
    pub(crate) problems: Vec<RedactionProblem>,
}

impl NodeRemovals {
    /// Finds what `targets` remove from `node`. `stated` is the marked content for which a
    /// structure element states a text to remove.
    pub(crate) fn find(
        node: &DrawnNode,
        targets: &ContentTargets<'_>,
        stated: &BTreeSet<MarkedPlace>,
        reader: &ObjectReader<EditedObjects<'_>>,
    ) -> Self {
        let mut removals = Self {
            glyphs: BTreeMap::new(),
            objects: BTreeSet::new(),
            sequences: MarkedSequence::read_all(node, reader),
            problems: Vec::new(),
        };
        removals.add_stated(node, targets, stated);
        for query in targets.texts {
            let shown = node.content.glyphs_showing(query).into_iter();
            let shown = shown.map(|glyph| (glyph, RemovalCause::Text));
            removals.glyphs.extend(shown);
        }
        for object in &node.content.objects {
            if let Some(text) = object.text() {
                removals.add_covered(object, text, targets.areas);
                removals.check_text(node, object, text, targets);
            }
        }
        removals
    }

    /// Whether nothing is removed.
    pub(crate) fn is_empty(&self) -> bool {
        self.glyphs.is_empty() && self.objects.is_empty()
    }

    /// Whether an area covers glyphs.
    pub(crate) fn has_covered_glyphs(&self) -> bool {
        self.glyphs
            .values()
            .any(|cause| *cause == RemovalCause::Area)
    }

    /// Adds the objects in marked content that stands for a text to remove.
    fn add_stated(
        &mut self,
        node: &DrawnNode,
        targets: &ContentTargets<'_>,
        stated: &BTreeSet<MarkedPlace>,
    ) {
        for sequence in &self.sequences {
            let place = sequence.place(node.object);
            let is_stated = place.is_some_and(|place| stated.contains(&place))
                || sequence.texts.iter().any(|text| targets.is_in(text));
            if !is_stated {
                continue;
            }
            for object in &node.content.objects {
                if sequence.operators.contains(&object.operators.start) {
                    self.objects.insert(object.id);
                    let glyphs = object.text().map_or(0, |text| text.glyphs.len());
                    let glyphs = (0..glyphs).map(|glyph| GlyphPosition {
                        object: object.id,
                        glyph,
                    });
                    self.glyphs
                        .extend(glyphs.map(|glyph| (glyph, RemovalCause::Text)));
                }
            }
        }
    }

    /// Adds the glyphs of `text`, which `object` is, that `areas` cover at least part of.
    fn add_covered(&mut self, object: &PageObject, text: &TextObject, areas: &[ConvexArea]) {
        let Some(text_to_page) = object.text_to_page() else {
            return;
        };
        for (index, glyph) in text.glyphs.iter().enumerate() {
            let quad = covered_quad(glyph, &text_to_page);
            if areas.iter().any(|area| area.overlaps(&quad.corners)) {
                let position = GlyphPosition {
                    object: object.id,
                    glyph: index,
                };
                self.glyphs.insert(position, RemovalCause::Area);
            }
        }
    }

    /// Reports what is not known about `text`, which `object` is.
    fn check_text(
        &mut self,
        node: &DrawnNode,
        object: &PageObject,
        text: &TextObject,
        targets: &ContentTargets<'_>,
    ) {
        if self.objects.contains(&object.id) {
            return;
        }
        if text.glyphs.is_empty() && !targets.areas.is_empty() {
            self.problems
                .push(RedactionProblem::UnplacedText(node.object));
        }
        let mut glyphs = (0..text.glyphs.len()).map(|glyph| GlyphPosition {
            object: object.id,
            glyph,
        });
        let is_touched = glyphs.any(|glyph| self.glyphs.contains_key(&glyph));
        if is_touched && draws_content(text) {
            self.problems
                .push(RedactionProblem::ComposedGlyphs(node.object));
        }
    }

    /// Whether text of `node` in an area is painted with a picture, which text that stays can keep
    /// in the document.
    pub(crate) fn divides_picture(&self, node: &DrawnNode, paint: &PaintCheck<'_>) -> bool {
        let covered = self
            .glyphs
            .iter()
            .filter(|(_, cause)| **cause == RemovalCause::Area);
        let objects: BTreeSet<PageObjectId> = covered.map(|(glyph, _)| glyph.object).collect();
        let mut objects = objects.into_iter().filter_map(|id| node.content.object(id));
        objects.any(|object| paint.is_indivisible(object))
    }

    /// The areas of the page where glyphs of `node` are removed for the text they show, by the
    /// object that shows them.
    pub(crate) fn text_quads(&self, node: &DrawnNode) -> BTreeMap<PageObjectId, Vec<Quad>> {
        let mut quads: BTreeMap<PageObjectId, Vec<Quad>> = BTreeMap::new();
        for (position, cause) in &self.glyphs {
            let object = node.content.object(position.object);
            let glyph = object
                .and_then(PageObject::text)
                .and_then(|text| text.glyphs.get(position.glyph));
            let text_to_page = object.and_then(PageObject::text_to_page);
            if *cause == RemovalCause::Text
                && let (Some(glyph), Some(text_to_page)) = (glyph, text_to_page)
            {
                let quad = covered_quad(glyph, &text_to_page);
                quads.entry(position.object).or_default().push(quad);
            }
        }
        quads
    }
}

/// Whether the glyphs of the font of `text` draw text or shared objects themselves. Removing their
/// codes leaves those in the font.
fn draws_content(text: &TextObject) -> bool {
    let Some(PdfFontSpec::Type3(font)) = text.font.as_ref().map(|font| font.handle.spec()) else {
        return false;
    };
    let procedures = &font.char_procedures;
    let mut streams = procedures
        .handles
        .values()
        .filter_map(|glyph| procedures.get(*glyph));
    streams.any(|stream| {
        let mut operators = stream.operators.iter();
        operators.any(|operator| {
            matches!(operator, PdfOperatorVariant::InvokeXObject { .. })
                || operator.shown_text().is_some()
        })
    })
}
