//! Lists from paragraphs with markers.

use std::collections::HashSet;

use pdf_page_content::ListMarkerKind;

use crate::{
    document_block::{Block, List, ListItem},
    list_label::ListLabel,
    page_item::{ItemMarker, TextItem},
};

/// How far the starts of items of one level can be apart, in points.
const LEVEL_TOLERANCE: f32 = 4.0;
/// The most levels that formats have.
const MOST_LEVELS: usize = 9;

/// A paragraph with a marker, and where it is.
pub(crate) struct MarkedText {
    /// The paragraph.
    pub(crate) text: TextItem,
    /// Where it starts: the distance from the side its rows start on, in points.
    pub(crate) start: f32,
    /// Whether it is the first of a column, so that its start cannot be compared with others.
    pub(crate) starts_column: bool,
}

/// Paragraphs with markers that follow each other.
#[derive(Default)]
pub(crate) struct ListBuilder {
    /// The paragraphs.
    texts: Vec<MarkedText>,
}

/// A level of the list that is open.
struct OpenLevel {
    /// Where its items start.
    start: f32,
    /// The label that continues it.
    next: ListLabel,
    /// The characters of the last marker.
    marker: String,
}

/// The levels that are open at an item, from the outermost on.
#[derive(Default)]
struct OpenLevels(Vec<OpenLevel>);

impl ListBuilder {
    /// Adds a paragraph with a marker.
    pub(crate) fn push(&mut self, text: MarkedText) {
        self.texts.push(text);
    }

    /// Appends the lists that the paragraphs form to `blocks`. Those whose marker does not belong to
    /// a list stay paragraphs.
    pub(crate) fn finish(&mut self, blocks: &mut Vec<Block>) {
        let texts = std::mem::take(&mut self.texts);
        let markers = texts.iter().filter_map(|text| text.text.marker.as_ref());
        let known: HashSet<ListLabel> = markers.flat_map(ItemMarker::readings).collect();
        let mut list = List::default();
        let mut levels = OpenLevels::default();
        for MarkedText {
            text,
            start,
            starts_column,
        } in texts
        {
            let marker = text.marker.as_ref();
            let label = marker.and_then(|marker| Some((marker.label(&known)?, marker)));
            let Some((label, marker)) = label else {
                blocks.extend(list.take_block());
                levels.0.clear();
                blocks.push(Block::Paragraph(text.into_paragraph()));
                continue;
            };
            let level = levels.level_of(label, &marker.text, start, starts_column);
            if level == 0 && levels.ends_before(label) {
                blocks.extend(list.take_block());
            }
            levels.enter(level, label, &marker.text, start);
            list.items.push(ListItem {
                level,
                label,
                text: text.text,
                is_right_to_left: text.is_right_to_left,
            });
        }
        blocks.extend(list.take_block());
    }
}

impl List {
    /// Takes the items as a block, if there are any.
    fn take_block(&mut self) -> Option<Block> {
        let items = std::mem::take(&mut self.items);
        (!items.is_empty()).then_some(Block::List(Self { items }))
    }
}

impl OpenLevels {
    /// The level of an item.
    fn level_of(&self, label: ListLabel, marker: &str, start: f32, starts_column: bool) -> usize {
        let continued = self
            .0
            .iter()
            .rposition(|level| level.next == label && level.marker_continues(label, marker));
        let level = match continued {
            // Other columns start elsewhere, so only the label tells the level.
            Some(level) if starts_column => level,
            _ => {
                let outer = self.0.iter();
                let outer = outer.take_while(|level| level.start < start - LEVEL_TOLERANCE);
                outer.count()
            }
        };
        level.min(MOST_LEVELS.saturating_sub(1))
    }

    /// Whether an item of the outermost level starts another list, as numbers after bullets do.
    fn ends_before(&self, label: ListLabel) -> bool {
        self.0.first().is_some_and(|level| level.next != label)
    }

    /// Adds an item of `level`.
    fn enter(&mut self, level: usize, label: ListLabel, marker: &str, start: f32) {
        self.0.truncate(level);
        self.0.push(OpenLevel {
            start,
            next: label.next(),
            marker: marker.to_owned(),
        });
    }
}

impl OpenLevel {
    /// Whether an item with `label`, written as `marker`, can be of this level. Different bullets
    /// stand for different levels.
    fn marker_continues(&self, label: ListLabel, marker: &str) -> bool {
        label != ListLabel::BULLET || self.marker == marker
    }
}

impl ItemMarker {
    /// What it can stand for.
    fn readings(&self) -> Vec<ListLabel> {
        match self.kind {
            ListMarkerKind::Bullet | ListMarkerKind::Dash => vec![ListLabel::BULLET],
            ListMarkerKind::Number | ListMarkerKind::Letter => ListLabel::readings(&self.text),
        }
    }

    /// The label of a list item, when the readings of all markers around it are `known`. A letter
    /// or number alone can also be an initial or the end of a sentence, so it needs one that comes
    /// before or after it.
    fn label(&self, known: &HashSet<ListLabel>) -> Option<ListLabel> {
        let readings = self.readings();
        let has_neighbor = |label: &&ListLabel| {
            let before = label.number.checked_sub(1);
            let before = before.map(|number| ListLabel { number, ..**label });
            known.contains(&label.next()) || before.is_some_and(|before| known.contains(&before))
        };
        let label = readings.iter().find(has_neighbor);
        let is_first =
            |label: &&ListLabel| self.kind == ListMarkerKind::Number && label.number == 1;
        label.or_else(|| readings.iter().find(is_first)).copied()
    }
}
