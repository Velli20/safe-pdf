//! The text of a changed paragraph, measured for breaking it into rows.

use std::ops::Range;

use pdf_graphics::TextAlignment;
use pdf_page_content::{ParagraphCharacter, ParagraphText, PlacedGlyph};

use crate::{
    divided_text::{FontRun, TextClusters},
    document_assets::DocumentAssets,
    error::WriteResult,
    layout_character::SOFT_HYPHEN,
    layout_line_filler::MeasuredCluster,
    paragraph_edit::{EditableParagraph, ParagraphEdit},
    replacement_fonts::{ReplacementFont, ReplacementFonts},
};

/// The width of a space where a paragraph has none, in fractions of the font size.
const USUAL_SPACE: f32 = 0.25;

/// New text in one font, which can be divided between rows.
pub(crate) struct NewRun<'a> {
    /// What prepares it to be shown.
    pub(crate) fonts: ReplacementFonts<'a>,
    /// The font.
    pub(crate) font: ReplacementFont,
    /// The glyph it looks like.
    pub(crate) model: PlacedGlyph,
    /// How far across the rows it is from the baseline of its row.
    pub(crate) shift: f32,
    /// The length of a unit of text space along the rows, in points.
    pub(crate) scale: f32,
}

/// What a part of the text shows.
#[derive(Clone, Copy)]
pub(crate) enum FlowContent {
    /// A glyph of the paragraph.
    Kept {
        /// The glyph.
        glyph: PlacedGlyph,
        /// How far across the rows it is from the baseline of its row.
        shift: f32,
    },
    /// Part of the new text with this index.
    New(usize),
    /// Nothing, for a gap between words.
    Gap,
}

/// Characters that are shown together.
pub(crate) struct FlowCluster {
    /// What shows them.
    pub(crate) content: FlowContent,
    /// Whether they are a space, which can be widened.
    pub(crate) is_space: bool,
}

/// The text of a paragraph from a row on, after the changes.
#[derive(Default)]
pub(crate) struct ParagraphFlow<'a> {
    /// The text. A hyphen that divides a word at the end of a row is a soft one.
    pub(crate) text: String,
    /// What it consists of.
    pub(crate) clusters: Vec<FlowCluster>,
    /// The places and widths of the clusters.
    pub(crate) measured: Vec<MeasuredCluster>,
    /// The new text.
    pub(crate) runs: Vec<NewRun<'a>>,
    /// Where the rows of the paragraph after the changes start in the text.
    pub(crate) row_starts: Vec<RowStart>,
}

/// Where a row starts.
pub(crate) struct RowStart {
    /// The index of the row.
    pub(crate) row: usize,
    /// The position of its first character, which can be a space.
    pub(crate) first: usize,
    /// The position of its first character that is not a space.
    pub(crate) position: usize,
}

/// New text to add to a paragraph.
pub(crate) struct InsertedText<'a> {
    /// The text.
    pub(crate) text: &'a str,
    /// The glyph it looks like.
    pub(crate) model: PlacedGlyph,
}

/// Collects the text of a paragraph.
pub(crate) struct FlowBuilder<'a, 'e> {
    /// The paragraph and its changes.
    pub(crate) edit: &'e ParagraphEdit,
    /// The width of spaces that no glyph tells.
    pub(crate) space: f32,
    /// Whether all spaces have that width, since those of the paragraph were widened.
    pub(crate) has_even_spaces: bool,
    /// The text so far.
    pub(crate) flow: ParagraphFlow<'a>,
}

impl<'a, 'e> FlowBuilder<'a, 'e> {
    /// Starts without text.
    pub(crate) fn new(edit: &'e ParagraphEdit) -> Self {
        Self {
            edit,
            space: edit.natural_space(),
            has_even_spaces: edit.alignment == TextAlignment::Justify,
            flow: ParagraphFlow::default(),
        }
    }

    /// Adds the row with this `index`. `add_new` adds the new text that takes the place of the
    /// parts that are replaced, and of the space that joins the row to the next one.
    ///
    /// # Errors
    /// Fails when `add_new` does.
    pub(crate) fn add_row(
        &mut self,
        index: usize,
        mut add_new: impl FnMut(&mut Self, InsertedText<'_>) -> WriteResult<()>,
    ) -> WriteResult<()> {
        let text = &self.edit.text;
        let (Some(row), Some(flowing)) = (text.rows.get(index), text.flowing(index)) else {
            return Ok(());
        };
        // The space that joins it to the next row comes after it.
        let next = text.rows.get(index.saturating_add(1));
        let end = next.map_or(text.characters.len(), |next| next.characters.start);
        let last = row.characters.end.saturating_sub(1);
        let mut has_started = false;
        let first = self.flow.text.len();
        for position in flowing.start..=end {
            let changes = self.edit.changes.iter();
            for change in changes.filter(|change| change.characters.start == position) {
                // A change between two rows belongs to the second one, except after the last.
                if position < end || next.is_none() {
                    let inserted = InsertedText {
                        text: &change.text,
                        model: change.model,
                    };
                    add_new(self, inserted)?;
                }
            }
            let is_removed = |change: &Range<usize>| change.contains(&position);
            let mut changes = self.edit.changes.iter();
            if position == end || changes.any(|change| is_removed(&change.characters)) {
                continue;
            }
            let Some(found) = text.characters.get(position) else {
                break;
            };
            if !has_started && !found.character.is_whitespace() {
                has_started = true;
                self.flow.row_starts.push(RowStart {
                    row: index,
                    first,
                    position: self.flow.text.len(),
                });
            }
            if position > last {
                let row = text.characters.get(row.characters.clone());
                let mut before = row.unwrap_or_default().iter().rev();
                if let Some(model) = before.find_map(|found| found.glyph) {
                    add_new(self, InsertedText { text: " ", model })?;
                }
                continue;
            }
            if row.is_hyphenated && position == last {
                self.add(found, SOFT_HYPHEN, 0.0, row.baseline);
                continue;
            }
            let character = match found.character {
                // It shows within the row.
                SOFT_HYPHEN => '-',
                character => character,
            };
            let width = self.width(position);
            self.add(found, character, width, row.baseline);
        }
        Ok(())
    }

    /// How far the character at `position`, which is in a row, moves the next one.
    fn width(&self, position: usize) -> f32 {
        let characters = &self.edit.text.characters;
        let Some(found) = characters.get(position) else {
            return 0.0;
        };
        let is_space = found.character.is_whitespace();
        if is_space && self.has_even_spaces {
            return self.space;
        }
        let row_end = self.edit.text.row_end_after(position);
        let following = characters.get(position.saturating_add(1)..row_end);
        let following = following.unwrap_or_default();
        let start = match found.glyph {
            Some(glyph) => glyph.start.x,
            None => {
                let before = characters.get(..position).unwrap_or_default();
                let before = before.iter().rev().find_map(|found| found.glyph);
                before.map_or(0.0, |glyph| glyph.end.x)
            }
        };
        // Gaps have a width of their own.
        let is_before_gap = following.first().is_some_and(|next| next.glyph.is_none());
        let next = following
            .iter()
            .filter_map(|next| next.glyph)
            .find(|next| found.glyph.is_none_or(|own| own.position != next.position));
        match (next, found.glyph) {
            (_, Some(glyph)) if is_before_gap => glyph.end.x - start,
            (Some(next), _) => next.start.x - start,
            (None, Some(glyph)) => glyph.end.x - start,
            (None, None) => self.space,
        }
    }

    /// Adds `found` as `character`, which moves the next one by `width`. The baseline of its row is
    /// at `baseline`.
    fn add(&mut self, found: &ParagraphCharacter, character: char, width: f32, baseline: f32) {
        let is_space = character.is_whitespace();
        let position = self.flow.text.len();
        self.flow.text.push(match character {
            _ if is_space && character != '\u{A0}' => ' ',
            _ if character.is_control() => char::REPLACEMENT_CHARACTER,
            _ => character,
        });
        let content = match found.glyph {
            Some(glyph) => FlowContent::Kept {
                glyph,
                shift: glyph.start.y - baseline,
            },
            None => FlowContent::Gap,
        };
        // The characters of a ligature stay together.
        let is_same_glyph = self.flow.clusters.last().is_some_and(|last| {
            matches!((last.content, content),
                (FlowContent::Kept { glyph: last, .. }, FlowContent::Kept { glyph, .. })
                    if last.position == glyph.position)
        });
        if !is_same_glyph {
            self.flow.clusters.push(FlowCluster { content, is_space });
            self.flow.measured.push(MeasuredCluster {
                start: position,
                width,
            });
        }
    }

    /// Adds new text that is divided into `runs`.
    ///
    /// # Errors
    /// Fails when a font lacks a character.
    pub(crate) fn add_new(
        &mut self,
        runs: Vec<FontRun<ReplacementFont>>,
        describe: impl Fn(ReplacementFont) -> NewRun<'a>,
        assets: &DocumentAssets,
    ) -> WriteResult<()> {
        for FontRun { font, text } in runs {
            let run = describe(font);
            for cluster in text.clusters() {
                let is_space = cluster.chars().all(char::is_whitespace);
                let prepared = run.fonts.prepare(&run.font, cluster, assets)?;
                let is_gap = !prepared.content.shows_glyphs();
                let width = if is_gap || (is_space && self.has_even_spaces) {
                    self.space
                } else {
                    prepared.width * run.scale
                };
                self.flow.measured.push(MeasuredCluster {
                    start: self.flow.text.len(),
                    width,
                });
                self.flow.text.push_str(cluster);
                self.flow.clusters.push(FlowCluster {
                    content: if is_gap {
                        FlowContent::Gap
                    } else {
                        FlowContent::New(self.flow.runs.len())
                    },
                    is_space,
                });
            }
            self.flow.runs.push(run);
        }
        Ok(())
    }
}

impl ParagraphEdit {
    /// The usual width of the spaces between words. It is that of the last row, which is not
    /// widened in justified text.
    fn natural_space(&self) -> f32 {
        let size = self.text.rows.first().map_or(0.0, |row| row.size);
        let rows = 0..self.text.rows.len();
        let usual = rows.rev().find_map(|row| self.usual_space(row));
        usual.unwrap_or(USUAL_SPACE * size)
    }

    /// The median width of the spaces in the row with this `index`.
    fn usual_space(&self, index: usize) -> Option<f32> {
        let characters = self.text.characters.get(self.text.flowing(index)?)?;
        let mut before = None;
        let mut widths = Vec::new();
        let mut has_space = false;
        for found in characters {
            if found.character.is_whitespace() {
                has_space = true;
                continue;
            }
            let Some(glyph) = found.glyph else {
                continue;
            };
            if let Some(end) = before.filter(|_| has_space) {
                widths.push(glyph.start.x - end);
            }
            before = Some(glyph.end.x);
            has_space = false;
        }
        widths.retain(|width| *width > 0.0);
        widths.sort_by(f32::total_cmp);
        widths.get(widths.len() / 2).copied()
    }
}

/// Finding the row of a character.
trait RowEnds {
    /// Where the row with the character at `position` ends.
    fn row_end_after(&self, position: usize) -> usize;
}

impl RowEnds for ParagraphText {
    fn row_end_after(&self, position: usize) -> usize {
        let mut ends = self.rows.iter().map(|row| row.characters.end);
        ends.find(|end| *end > position)
            .unwrap_or(self.characters.len())
    }
}
