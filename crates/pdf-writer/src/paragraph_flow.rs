//! The text of a changed paragraph, measured for breaking it into rows.

use std::ops::Range;

use pdf_graphics::TextAlignment;
use pdf_page_content::{PageContent, ParagraphCharacter, PlacedGlyph};

use crate::{
    divided_text::{FontRun, TextClusters},
    error::{WriteError, WriteResult},
    layout_character::SOFT_HYPHEN,
    paragraph_edit::ParagraphEdit,
    replacement_fonts::{ReplacementFont, ReplacementFonts},
    text_rewriter::RewriteContext,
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

/// What a part of the text shows. `N` tells which new text.
#[derive(Clone, Copy)]
pub(crate) enum FlowContent<N> {
    /// A glyph of the paragraph.
    Kept {
        /// The glyph.
        glyph: PlacedGlyph,
        /// How far across the rows it is from the baseline of its row.
        shift: f32,
    },
    /// New text.
    New(N),
    /// Nothing, for a gap between words.
    Gap,
}

/// Characters that are shown together.
pub(crate) struct FlowCluster {
    /// What shows them. New text is given by the index of its run.
    pub(crate) content: FlowContent<usize>,
    /// Where they are in the text.
    pub(crate) range: Range<usize>,
    /// How far they move what follows, in points.
    pub(crate) width: f32,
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

impl<'a> ParagraphFlow<'a> {
    /// Reads the text of `edit`, a paragraph of `content`, from the row `first` on.
    ///
    /// # Errors
    /// Fails when no font can draw new text.
    pub(crate) fn read<'c: 'a>(
        content: &'a PageContent,
        edit: &'a ParagraphEdit,
        first: usize,
        context: &mut RewriteContext<'c>,
    ) -> WriteResult<Self> {
        let mut builder = FlowBuilder {
            content,
            edit,
            context,
            space: edit.natural_space(),
            has_even_spaces: edit.alignment == TextAlignment::Justify,
            flow: Self::default(),
        };
        for row in first..edit.text.rows.len() {
            builder.add_row(row)?;
        }
        Ok(builder.flow)
    }
}

/// Collects the text of a paragraph.
struct FlowBuilder<'a, 'b, 'c> {
    /// The content it is in.
    content: &'a PageContent,
    /// The paragraph and its changes.
    edit: &'a ParagraphEdit,
    /// Has the fonts for new text.
    context: &'b mut RewriteContext<'c>,
    /// The width of spaces that no glyph tells.
    space: f32,
    /// Whether all spaces have that width, since those of the paragraph were widened.
    has_even_spaces: bool,
    /// The text so far.
    flow: ParagraphFlow<'a>,
}

impl<'c: 'a, 'a> FlowBuilder<'a, '_, 'c> {
    /// Adds the row with this `index`, with new text in place of the parts that are replaced, and
    /// the space that joins it to the next one.
    fn add_row(&mut self, index: usize) -> WriteResult<()> {
        let ParagraphEdit { text, changes, .. } = self.edit;
        let (Some(row), Some(flowing)) = (text.rows.get(index), text.row_text(index)) else {
            return Ok(());
        };
        // The space that joins it to the next row comes after it.
        let next = text.rows.get(index.saturating_add(1));
        let end = next.map_or(text.characters.len(), |next| next.characters.start);
        let last = row.characters.end.saturating_sub(1);
        let mut has_started = false;
        let first = self.flow.text.len();
        for position in flowing.start..=end {
            // A change between two rows belongs to the second one, except after the last.
            if position < end || next.is_none() {
                let mut changes = changes.iter();
                if let Some(change) = changes.find(|change| change.characters.start == position) {
                    self.add_new(&change.text, &change.model)?;
                }
            }
            let mut changes = changes.iter();
            if changes.any(|change| change.characters.contains(&position)) {
                continue;
            }
            let Some(found) = text.characters.get(position).filter(|_| position < end) else {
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
                let characters = text.characters.get(row.characters.clone());
                let mut before = characters.unwrap_or_default().iter().rev();
                if let Some(model) = before.find_map(|found| found.glyph) {
                    self.add_new(" ", &model)?;
                }
            } else if row.is_hyphenated && position == last {
                self.add(found, SOFT_HYPHEN, 0.0, row.baseline);
            } else {
                let character = match found.character {
                    // It shows within the row.
                    SOFT_HYPHEN => '-',
                    character => character,
                };
                let width = self.width(position, row.characters.end);
                self.add(found, character, width, row.baseline);
            }
        }
        Ok(())
    }

    /// How far the character at `position` moves the next one of its row, which ends at `row_end`.
    fn width(&self, position: usize, row_end: usize) -> f32 {
        let characters = &self.edit.text.characters;
        let Some(found) = characters.get(position) else {
            return 0.0;
        };
        if found.character.is_whitespace() && self.has_even_spaces {
            return self.space;
        }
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
        let start = self.flow.text.len();
        self.flow.text.push(match character {
            _ if is_space && character != '\u{A0}' => ' ',
            _ if character.is_control() => char::REPLACEMENT_CHARACTER,
            _ => character,
        });
        let end = self.flow.text.len();
        let content = match found.glyph {
            Some(glyph) => FlowContent::Kept {
                glyph,
                shift: glyph.start.y - baseline,
            },
            None => FlowContent::Gap,
        };
        // The characters of a ligature stay together.
        if let Some(last) = self.flow.clusters.last_mut()
            && let FlowContent::Kept { glyph, .. } = last.content
            && found
                .glyph
                .is_some_and(|own| own.position == glyph.position)
        {
            last.range.end = end;
            return;
        }
        self.flow.clusters.push(FlowCluster {
            content,
            range: start..end,
            width,
            is_space,
        });
    }

    /// Adds the new text `text`, which looks like `model`.
    fn add_new(&mut self, text: &str, model: &PlacedGlyph) -> WriteResult<()> {
        if text.is_empty() {
            return Ok(());
        }
        let object = self.content.object(model.position.object);
        let object = object.ok_or(WriteError::UnknownText)?;
        let like = object.text().ok_or(WriteError::UnknownText)?;
        let to_page = object.text_to_page().ok_or(WriteError::UnknownText)?;
        let to_frame = self.edit.text.frame.transform().post_concatenated(&to_page);
        let fonts = self.context.replacement_fonts(
            &self.content.stream.operators,
            like,
            like.parameters.font_size,
            self.edit.fallback,
        )?;
        for FontRun { font, text } in fonts.choose(text, self.context.assets)? {
            for cluster in text.clusters() {
                let is_space = cluster.chars().all(char::is_whitespace);
                let prepared = fonts.prepare(&font, cluster, self.context.assets)?;
                let is_gap = !prepared.content.shows_glyphs();
                let start = self.flow.text.len();
                self.flow.text.push_str(cluster);
                self.flow.clusters.push(FlowCluster {
                    content: if is_gap {
                        FlowContent::Gap
                    } else {
                        FlowContent::New(self.flow.runs.len())
                    },
                    range: start..self.flow.text.len(),
                    width: if is_gap || (is_space && self.has_even_spaces) {
                        self.space
                    } else {
                        prepared.width * to_frame.sx
                    },
                    is_space,
                });
            }
            self.flow.runs.push(NewRun {
                fonts: fonts.clone(),
                font,
                model: *model,
                shift: self.edit.shift_of(model),
                scale: to_frame.sx,
            });
        }
        Ok(())
    }
}

impl ParagraphEdit {
    /// How far across the rows `glyph` is from the baseline of its row.
    fn shift_of(&self, glyph: &PlacedGlyph) -> f32 {
        let rows = self.text.rows.iter();
        rows.map(|row| glyph.start.y - row.baseline)
            .min_by(|a, b| a.abs().total_cmp(&b.abs()))
            .unwrap_or_default()
    }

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
        let characters = self.text.characters.get(self.text.row_text(index)?)?;
        let words = characters.split(|found| found.character.is_whitespace());
        // Several spaces in a row have nothing between them.
        let words: Vec<_> = words
            .filter_map(|word| {
                let glyph = |found: &ParagraphCharacter| found.glyph;
                let first = word.iter().find_map(glyph)?;
                Some(first.start.x..word.iter().rev().find_map(glyph)?.end.x)
            })
            .collect();
        let spaces = words
            .array_windows()
            .map(|[word, next]| next.start - word.end);
        let mut widths: Vec<_> = spaces.filter(|width| *width > 0.0).collect();
        widths.sort_by(f32::total_cmp);
        widths.get(widths.len() / 2).copied()
    }
}
