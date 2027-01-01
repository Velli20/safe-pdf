//! Pieces of the text of a page, by what they belong to.

use std::collections::HashSet;

use pdf_graphics::{LineFrame, quad::Quad, rect::Rect};
use pdf_structure::TaggedContent;
use unicode_bidi::BidiInfo;

use crate::{
    line_builder::LineBuilder,
    line_placement::Direction,
    page_object::PageObjectId,
    page_reading::TextProperties,
    reading_objects::{MarkPlace, ObjectGroup, ReadingObject},
    text_line::{LineCharacter, TextLine},
};

/// Consecutive text of one line that belongs together.
pub(crate) struct TextPiece {
    /// The content of an element that it belongs to.
    pub(crate) owner: Option<TaggedContent>,
    /// The place among the objects of the page of the first one that shows it.
    pub(crate) order: usize,
    /// The text; empty when it was part of a replaced text before.
    pub(crate) text: String,
    /// Where it is.
    pub(crate) area: Option<Quad>,
    /// Whether the line ends after it.
    pub(crate) ends_line: bool,
    /// What is known about it.
    pub(crate) properties: TextProperties,
}

/// Divides the lines of objects into pieces.
pub(crate) struct PieceReader<'a> {
    /// The objects.
    group: &'a ObjectGroup,
    /// The marked content whose replaced text was read.
    replaced: HashSet<MarkPlace>,
}

impl<'a> PieceReader<'a> {
    /// Starts to read the text of `group`.
    pub(crate) fn new(group: &'a ObjectGroup) -> Self {
        Self {
            group,
            replaced: HashSet::new(),
        }
    }

    /// The lines of the text, with the letters that ligatures stand for.
    pub(crate) fn lines(&self) -> Vec<TextLine> {
        let lines = LineBuilder::build(&self.group.objects).into_iter();
        lines.map(TextLine::without_ligatures).collect()
    }

    /// The pieces of `line`.
    pub(crate) fn pieces(&mut self, line: &TextLine) -> Vec<TextPiece> {
        let mut pieces = Vec::new();
        // A gap belongs to the text before it.
        let mut runs = line
            .characters
            .chunk_by(|found, next| self.belong_together(found, next))
            .peekable();
        while let Some(run) = runs.next() {
            pieces.extend(self.piece(run, runs.peek().is_none()));
        }
        pieces
    }

    /// The details of the object that shows `found`.
    fn details(&self, found: &LineCharacter) -> Option<&'a ReadingObject> {
        self.group.details_of(found.glyph?.object)
    }

    /// Whether `next`, which follows `found`, is of the same piece.
    fn belong_together(&self, found: &LineCharacter, next: &LineCharacter) -> bool {
        let Some(next) = self.details(next) else {
            return true;
        };
        let Some(found) = self.details(found) else {
            // A word gap was added to the text before it, whatever comes next.
            return false;
        };
        found.owner == next.owner
            && found.replacement == next.replacement
            && found.properties == next.properties
    }

    /// The piece that the characters `run` form.
    fn piece(&mut self, run: &[LineCharacter], ends_line: bool) -> Option<TextPiece> {
        let details = run.iter().find_map(|found| self.details(found))?;
        let text = match &details.replacement {
            Some(replacement) if self.replaced.insert(replacement.mark) => replacement.text.clone(),
            Some(_) => String::new(),
            None => self.logical_text(run),
        };
        Some(TextPiece {
            owner: details.owner,
            order: details.order,
            text,
            area: self.area(run),
            ends_line,
            properties: details.properties.clone(),
        })
    }

    /// The text of `run` in the order it is read. Text from right to left is usually drawn from
    /// left to right all the same.
    fn logical_text(&self, run: &[LineCharacter]) -> String {
        let drawn: String = run.iter().map(|found| found.character).collect();
        let Some(direction) = Direction::of(&drawn) else {
            return drawn;
        };
        let levels = BidiInfo::new(&drawn, Some(direction.level()));
        let Some(line) = levels.paragraphs.first() else {
            return drawn;
        };
        levels.reorder_line(line, line.range.clone()).into_owned()
    }

    /// The area of `run`.
    fn area(&self, run: &[LineCharacter]) -> Option<Quad> {
        let glyphs: Vec<_> = run.iter().filter_map(|found| found.glyph).collect();
        let shown = glyphs.chunk_by(|glyph, next| glyph.object == next.object);
        let mut areas = shown.filter_map(|shown| {
            let PageObjectId(object) = shown.first()?.object;
            let object = self.group.objects.get(object)?;
            object.glyph_area(shown.iter().map(|position| position.glyph))
        });
        let first = areas.next()?;
        let Some(frame) = LineFrame::of(&first) else {
            return Some(first);
        };
        let extents = areas.filter_map(|area| frame.extent(&area));
        let extent = extents.fold(frame.extent(&first)?, |all: Rect, area| all.union(&area));
        Some(frame.quad(extent))
    }
}
