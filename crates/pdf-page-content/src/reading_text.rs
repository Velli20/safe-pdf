//! Pieces of the text of a page, by what they belong to.

use std::{collections::HashSet, mem, ops::RangeBounds};

use pdf_graphics::{LineFrame, quad::Quad, rect::Rect};
use pdf_structure::TaggedContent;

use crate::{
    page_content::PageContent,
    page_object::PageObjectId,
    page_reading::TextProperties,
    page_text::TextPart,
    reading_objects::{MarkPlace, ObjectGroup, ReadingObject},
    text_line::{LineCharacter, TextLine},
    text_paragraph::TextColumn,
};

/// How many lines before a line are searched for the same text at the same place.
const REPEAT_DISTANCE: usize = 8;
/// How far apart text can be that is drawn twice, in fractions of its height.
const REPEAT_SHIFT: f32 = 0.2;

/// Consecutive text of one line that belongs together.
pub(crate) struct TextPiece {
    /// The content of an element that it belongs to.
    pub(crate) owner: Option<TaggedContent>,
    /// The place among the objects of the page of the first one that shows text of the line.
    pub(crate) order: usize,
    /// The text; empty when it was part of a replaced text before.
    pub(crate) text: String,
    /// Where it is.
    pub(crate) area: Option<Quad>,
    /// Whether the line ends after it.
    pub(crate) ends_line: bool,
    /// Whether it stands for nothing, as in place of a hyphen that divides a word.
    pub(crate) continues_word: bool,
    /// What is known about it.
    pub(crate) properties: TextProperties,
}

/// Divides the lines of objects into pieces.
pub(crate) struct PieceReader {
    /// The objects and their lines.
    text: TextPart,
    /// What is known about each object.
    details: Vec<ReadingObject>,
    /// The marked content whose replaced text was read.
    replaced: HashSet<MarkPlace>,
}

/// A character with the object that shows it, or for a gap the one before it.
#[derive(Clone, Copy)]
struct OwnedCharacter<'a> {
    /// The character.
    found: LineCharacter,
    /// What is known about the object.
    details: Option<&'a ReadingObject>,
}

impl PieceReader {
    /// Finds the lines of `group`. Those that are drawn again at the same place are left out.
    pub(crate) fn new(group: ObjectGroup) -> Self {
        let mut text = TextPart::new(group.objects);
        let mut lines: Vec<TextLine> = Vec::with_capacity(text.lines.len());
        for line in mem::take(&mut text.lines) {
            let mut before = lines.iter().rev().take(REPEAT_DISTANCE);
            if !before.any(|before| before.is_repeated_by(&line)) {
                lines.push(line);
            }
        }
        text.lines = lines;
        Self {
            text,
            details: group.details,
            replaced: HashSet::new(),
        }
    }

    /// The columns of paragraphs that the lines form.
    pub(crate) fn columns(&mut self) -> Vec<TextColumn> {
        let content = PageContent {
            objects: mem::take(&mut self.text.objects),
            lines: mem::take(&mut self.text.lines),
            ..PageContent::default()
        };
        let columns = content.text_columns();
        self.text.objects = content.objects;
        self.text.lines = content.lines;
        columns
    }

    /// The pieces of every line, in drawing order.
    pub(crate) fn all_pieces(&mut self) -> Vec<TextPiece> {
        let lines = 0..self.text.lines.len();
        lines.flat_map(|line| self.pieces(line, ..)).collect()
    }

    /// The pieces of the characters `range` of the line with this `index`, which are counted and
    /// returned in the order they are read.
    pub(crate) fn pieces(
        &mut self,
        index: usize,
        range: impl RangeBounds<usize>,
    ) -> Vec<TextPiece> {
        let Some(line) = self.text.lines.get(index) else {
            return Vec::new();
        };
        let order = self.first_order(line);
        let known = &self.details;
        let details_of = |found: &LineCharacter| {
            let PageObjectId(object) = found.glyph?.object;
            known.get(object)
        };
        let mut details = None;
        let characters = self.text.reading_order(line).into_iter().map(|found| {
            details = details_of(&found).or(details);
            OwnedCharacter { found, details }
        });
        let characters: Vec<_> = characters
            .enumerate()
            .filter(|(position, _)| range.contains(position))
            .map(|(_, found)| found)
            .collect();
        let mut pieces = Vec::new();
        for run in characters.chunk_by(OwnedCharacter::belongs_to_piece_of) {
            let Some(details) = run.iter().find_map(|found| found.details) else {
                continue;
            };
            let run: Vec<_> = run.iter().map(|owned| owned.found).collect();
            let (text, continues_word) = match &details.replacement {
                Some(replacement) if self.replaced.insert(replacement.mark) => {
                    // Nothing in place of a hyphen joins the parts of a word.
                    (replacement.text.clone(), replacement.text.is_empty())
                }
                Some(_) => (String::new(), false),
                None => (run.iter().map(|found| found.character).collect(), false),
            };
            pieces.push(TextPiece {
                owner: details.owner,
                order,
                text,
                area: self.area(&run),
                ends_line: false,
                continues_word,
                properties: details.properties.clone(),
            });
        }
        if let Some(last) = pieces.last_mut() {
            last.ends_line = !last.continues_word;
        }
        pieces
    }

    /// The place among the objects of the page of the line with this `index`.
    pub(crate) fn order_of_line(&self, index: usize) -> usize {
        let line = self.text.lines.get(index);
        line.map_or(0, |line| self.first_order(line))
    }

    /// The least place among the objects of the page of those that show `line`.
    fn first_order(&self, line: &TextLine) -> usize {
        let orders = line.objects.iter().filter_map(|object| {
            let PageObjectId(object) = *object;
            Some(self.details.get(object)?.order)
        });
        orders.min().unwrap_or_default()
    }

    /// The area of `run`.
    fn area(&self, run: &[LineCharacter]) -> Option<Quad> {
        let mut areas = self.text.areas(run).into_iter().map(|area| area.quad);
        let first = areas.next()?;
        let Some(frame) = LineFrame::of(&first) else {
            return Some(first);
        };
        let extents = areas.filter_map(|area| frame.extent(&area));
        let extent = extents.fold(frame.extent(&first)?, |all: Rect, area| all.union(&area));
        Some(frame.quad(extent))
    }
}

impl OwnedCharacter<'_> {
    /// Whether `next`, which follows this one, is of the same piece.
    fn belongs_to_piece_of(&self, next: &Self) -> bool {
        let (Some(details), Some(next)) = (self.details, next.details) else {
            return true;
        };
        details.owner == next.owner
            && details.replacement == next.replacement
            && details.properties == next.properties
    }
}

impl TextLine {
    /// Whether `next` shows the same text at almost the same place, as to look bold.
    fn is_repeated_by(&self, next: &Self) -> bool {
        let (Some(bounds), Some(next_bounds)) = (self.bounds, next.bounds) else {
            return false;
        };
        let shift = REPEAT_SHIFT * bounds.height().min(bounds.width());
        let is_near = |place: f32, next: f32| (place - next).abs() <= shift;
        let is_same_place = is_near(bounds.left, next_bounds.left)
            && is_near(bounds.top, next_bounds.top)
            && is_near(bounds.right, next_bounds.right);
        is_same_place && self.text() == next.text()
    }
}
