//! Guesses what content without tags is.

use std::mem;

use pdf_structure::{CellSpan, ListNumbering, StructureRole};

use crate::{
    list_marker::{ListMarker, ListMarkerKind},
    page_reading::{ReadingContent, ReadingNode, ReadingOrigin},
    reading_builder::{Drawing, ReadingLeaf, TextFlow},
    reading_objects::ObjectGroup,
    reading_text::PieceReader,
    text_paragraph::{TextColumn, TextParagraph},
};

/// Finds paragraphs, lists and images.
pub(crate) struct ReadingDetector {
    /// The text.
    text: PieceReader,
    /// The images.
    drawings: Vec<Drawing>,
    /// Why this has to be guessed.
    origin: ReadingOrigin,
}

/// Nodes with their place among the objects of the page.
struct PlacedNodes {
    /// The place of the first object.
    order: usize,
    /// The nodes.
    nodes: Vec<ReadingNode>,
}

impl ReadingDetector {
    /// Starts with the objects of `group`, whose nodes get the origin `origin`.
    pub(crate) fn new(group: ObjectGroup, origin: ReadingOrigin) -> Self {
        Self {
            drawings: group.drawings(),
            text: PieceReader::new(group),
            origin,
        }
    }

    /// The nodes, with columns and images in drawing order.
    pub(crate) fn detect(mut self) -> Vec<ReadingNode> {
        let drawings = mem::take(&mut self.drawings).into_iter();
        let mut placed: Vec<_> = drawings
            .map(|drawing| self.placed_drawing(drawing))
            .collect();
        for column in self.text.columns() {
            placed.push(self.column(&column));
        }
        placed.sort_by_key(|placed| placed.order);
        placed.into_iter().flat_map(|placed| placed.nodes).collect()
    }

    /// The figure that `drawing` is.
    fn placed_drawing(&self, drawing: Drawing) -> PlacedNodes {
        let mut figure = self.node(StructureRole::Figure);
        TextFlow::default().add(drawing.leaf, &mut figure.content);
        PlacedNodes {
            order: drawing.order,
            nodes: vec![figure],
        }
    }

    /// The paragraphs and lists of `column`.
    fn column(&mut self, column: &TextColumn) -> PlacedNodes {
        let mut nodes = Vec::new();
        let lines = column.paragraphs.iter().flat_map(|found| &found.rows);
        let order = lines
            .flatten()
            .map(|line| self.text.order_of_line(*line))
            .min();
        let groups = column
            .paragraphs
            .chunk_by(|found, next| found.continues_list_with(next));
        for group in groups {
            if group
                .first()
                .is_some_and(|first| first.is_list(group.len()))
            {
                nodes.push(self.list(group));
            } else {
                nodes.extend(group.iter().map(|paragraph| self.paragraph(paragraph)));
            }
        }
        PlacedNodes {
            order: order.unwrap_or_default(),
            nodes,
        }
    }

    /// The list whose items are `paragraphs`.
    fn list(&mut self, paragraphs: &[TextParagraph]) -> ReadingNode {
        let markers = paragraphs.iter().filter_map(|item| item.marker.as_ref());
        let numbering = markers.map(ListMarker::numbering).next();
        let role = StructureRole::List(numbering.unwrap_or_default());
        let items: Vec<_> = paragraphs.iter().map(|item| self.list_item(item)).collect();
        ReadingNode {
            content: items.into_iter().map(ReadingContent::Node).collect(),
            ..self.node(role)
        }
    }

    /// The item of a list that `paragraph` is.
    fn list_item(&mut self, paragraph: &TextParagraph) -> ReadingNode {
        let Some(marker) = &paragraph.marker else {
            return self.paragraph(paragraph);
        };
        let marker_line = marker.span.line;
        let marker_end = marker.span.characters.end;
        let mut label = self.node(StructureRole::ListLabel);
        let mut flow = TextFlow::default();
        for piece in self.text.pieces(marker_line, ..marker_end) {
            flow.add(ReadingLeaf::Text(piece), &mut label.content);
        }

        let mut body = self.node(StructureRole::ListBody);
        let mut flow = TextFlow::default();
        for line in paragraph.rows.iter().flatten() {
            let start = if *line == marker_line { marker_end } else { 0 };
            for piece in self.text.pieces(*line, start..) {
                if piece.text.trim().is_empty() && body.content.is_empty() {
                    continue;
                }
                flow.add(ReadingLeaf::Text(piece), &mut body.content);
            }
        }
        if let Some(ReadingContent::Text(first)) = body.content.first_mut() {
            first.text = first.text.trim_start().to_owned();
        }
        ReadingNode {
            content: [label, body].map(ReadingContent::Node).into(),
            ..self.node(StructureRole::ListItem)
        }
    }

    /// The node of `paragraph`.
    fn paragraph(&mut self, paragraph: &TextParagraph) -> ReadingNode {
        let mut node = self.node(StructureRole::Paragraph);
        let mut flow = TextFlow::default();
        for line in paragraph.rows.iter().flatten() {
            for piece in self.text.pieces(*line, ..) {
                flow.add(ReadingLeaf::Text(piece), &mut node.content);
            }
        }
        node
    }

    /// An empty node that is a `role`.
    fn node(&self, role: StructureRole) -> ReadingNode {
        ReadingNode {
            role,
            origin: self.origin,
            alternative_text: None,
            actual_text: None,
            expansion: None,
            language: None,
            cell_span: CellSpan::default(),
            is_continued: false,
            content: Vec::new(),
        }
    }
}

impl TextParagraph {
    /// Whether `next`, the paragraph below it, can be the next item of a list this one is an item
    /// of.
    #[must_use]
    pub fn continues_list_with(&self, next: &Self) -> bool {
        let kind = |found: &Self| found.marker.as_ref().map(|marker| marker.kind);
        kind(self).is_some() && kind(self) == kind(next)
    }

    /// Whether `count` paragraphs like it that follow each other form a list. Single ones with a
    /// number are more often headings.
    #[must_use]
    pub fn is_list(&self, count: usize) -> bool {
        match &self.marker {
            Some(marker) => count > 1 || marker.kind == ListMarkerKind::Bullet,
            None => false,
        }
    }
}

impl ListMarker {
    /// How a list with such markers is numbered.
    #[must_use]
    pub fn numbering(&self) -> ListNumbering {
        match self.kind {
            ListMarkerKind::Bullet => ListNumbering::Disc,
            ListMarkerKind::Number => ListNumbering::Decimal,
            // Letters can be Roman numerals, and dashes have no name.
            ListMarkerKind::Dash | ListMarkerKind::Letter => ListNumbering::None,
        }
    }
}
