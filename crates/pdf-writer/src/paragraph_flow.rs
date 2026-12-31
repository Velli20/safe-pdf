//! The text of a changed paragraph, measured for breaking it into rows.

use std::ops::Range;

use pdf_font_embedding::Direction;
use pdf_graphics::point::Point;
use pdf_page_content::{
    PageContent, PageObject, ParagraphCharacter, ParagraphRow, ParagraphText, PlacedGlyph,
    TextObject,
};
use unicode_bidi::{BidiClass, BidiInfo, Level, bidi_class};

use crate::{
    divided_text::{FontRun, TextClusters},
    error::{WriteError, WriteResult},
    joined_script::ContextualForm,
    layout_character::SOFT_HYPHEN,
    page_fonts::PageFont,
    paragraph_edit::ParagraphEdit,
    paragraph_style::{CharacterStyle, Look},
    refaced_text::RefacedText,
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
    /// How it differs from that.
    pub(crate) look: Look<'a>,
    /// How far across the rows it is from the baseline of its row.
    pub(crate) shift: f32,
    /// The length of a unit of text space along the rows, in points.
    pub(crate) scale: f32,
}

impl NewRun<'_> {
    /// The direction of text at the embedding level `level`.
    pub(crate) fn direction(&self, level: Level) -> Direction {
        self.fonts.direction(level.is_rtl())
    }

    /// Whether each glyph is shown by itself, as in a font that is only shown from left to right.
    pub(crate) fn is_placed_apart(&self) -> bool {
        self.fonts.is_vertical() && matches!(self.font, ReplacementFont::Embedded(_))
    }
}

/// What a part of the text shows. `N` tells which new text.
#[derive(Clone, Copy)]
pub(crate) enum FlowContent<'a, N> {
    /// A glyph of the paragraph.
    Kept {
        /// The glyph.
        glyph: PlacedGlyph,
        /// How it differs from before.
        look: Look<'a>,
        /// How far across the rows it is from the baseline of its row.
        shift: f32,
    },
    /// New text.
    New(N),
    /// Nothing, for a gap between words.
    Gap,
}

/// Characters that are shown together.
pub(crate) struct FlowCluster<'a> {
    /// What shows them. New text is given by the index of its run.
    pub(crate) content: FlowContent<'a, usize>,
    /// Where they are in the text.
    pub(crate) range: Range<usize>,
    /// How far they move what follows, in points.
    pub(crate) width: f32,
    /// Whether they are a space, which can be widened.
    pub(crate) is_space: bool,
    /// How deeply they are embedded in text of the other direction; `None` until all of the text is
    /// known when that decides it.
    level: Option<Level>,
}

/// The text of a paragraph from a row on, after the changes.
pub(crate) struct ParagraphFlow<'a> {
    /// The text. A hyphen that divides a word at the end of a row is a soft one.
    pub(crate) text: String,
    /// What it consists of.
    pub(crate) clusters: Vec<FlowCluster<'a>>,
    /// The new text.
    pub(crate) runs: Vec<NewRun<'a>>,
    /// Where the rows of the paragraph start in the text.
    pub(crate) row_starts: Vec<RowStart>,
    /// The embedding level of the paragraph.
    pub(crate) base: Level,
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
        let is_right_to_left = edit.text.is_right_to_left;
        let mut builder = FlowBuilder {
            content,
            edit,
            context,
            space: edit.natural_space(),
            page_fonts: None,
            refaced: None,
            flow: Self {
                text: String::new(),
                clusters: Vec::new(),
                runs: Vec::new(),
                row_starts: Vec::new(),
                base: if is_right_to_left {
                    Level::rtl()
                } else {
                    Level::ltr()
                },
            },
        };
        for row in first..edit.text.rows.len() {
            builder.add_row(row)?;
        }
        let mut flow = builder.flow;
        flow.find_levels();
        Ok(flow)
    }

    /// Finds the embedding levels that the text around characters decides.
    fn find_levels(&mut self) {
        let bidi = BidiInfo::new(&self.text, Some(self.base));
        for cluster in &mut self.clusters {
            if cluster.level.is_none() {
                cluster.level = bidi.levels.get(cluster.range.start).copied();
            }
        }
    }

    /// The embedding level of `cluster`, one of this text.
    pub(crate) fn level_of(&self, cluster: &FlowCluster<'_>) -> Level {
        cluster.level.unwrap_or(self.base)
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
    /// The width of spaces that no glyph tells. All have it when those of the paragraph were
    /// widened.
    space: f32,
    /// The fonts of the page, once they were needed.
    page_fonts: Option<Vec<PageFont<'a>>>,
    /// The last characters if they are shown in another font, which are not in the text yet.
    refaced: Option<RefacedText<'a>>,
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
        let widths = self.edit.row_widths(index);
        let directed = self.edit.directed_text(row);
        let mut has_started = false;
        let first = self.flow.text.len();
        for position in flowing.start..=end {
            // A change between two rows belongs to the second one, except after the last.
            if position < end || next.is_none() {
                let mut changes = changes.iter();
                if let Some(change) = changes.find(|change| change.characters.start == position) {
                    self.add_refaced()?;
                    let style = self.edit.style_of(change);
                    self.add_new(&change.text, &change.model, style, None)?;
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
                let waiting = self
                    .refaced
                    .as_ref()
                    .map_or(0, |waiting| waiting.text.len());
                self.flow.row_starts.push(RowStart {
                    row: index,
                    first,
                    position: self.flow.text.len().saturating_add(waiting),
                });
            }
            let is_divided = row.is_hyphenated && position == last;
            if position <= last && !is_divided && self.reface(position)? {
                continue;
            }
            self.add_refaced()?;
            if position > last {
                let characters = text.characters.get(row.characters.clone());
                let mut before = characters.unwrap_or_default().iter().rev();
                if let Some(model) = before.find_map(|found| found.glyph) {
                    let style = self.edit.style_at(position);
                    self.add_new(" ", &model, style, None)?;
                }
            } else if is_divided {
                self.add(position, SOFT_HYPHEN, 0.0, row.baseline);
            } else {
                let character = match found.character {
                    // It shows within the row.
                    SOFT_HYPHEN => '-',
                    character => character,
                };
                let place = position.saturating_sub(row.characters.start);
                let width = match widths.get(place).copied().flatten() {
                    Some(width) if !(self.edit.has_widened_spaces && character.is_whitespace()) => {
                        width
                    }
                    _ => self.space,
                };
                self.add(position, character, width, row.baseline);
                if !directed.contains(&position)
                    && let Some(added) = self.flow.clusters.last_mut()
                {
                    // On another row, it can be between text that tells its direction.
                    added.level = None;
                }
            }
        }
        self.add_refaced()
    }

    /// Takes the character at `position` for text that is shown in another font, if it is.
    fn reface(&mut self, position: usize) -> WriteResult<bool> {
        let edit = self.edit;
        let Some(found) = edit.text.characters.get(position) else {
            return Ok(false);
        };
        let Some((style, glyph)) = edit.style_at(position).zip(found.glyph) else {
            return Ok(false);
        };
        let like = self.object(&glyph)?.text().ok_or(WriteError::UnknownText)?;
        let level = found.level();
        let Some(refaced) = RefacedText::new(found, like, style, level) else {
            return Ok(false);
        };
        let rest = match &mut self.refaced {
            Some(before) => before.append(refaced),
            None => Some(refaced),
        };
        if rest.is_some() {
            self.add_refaced()?;
            self.refaced = rest;
        }
        Ok(true)
    }

    /// Adds the characters that wait to be shown in another font.
    fn add_refaced(&mut self) -> WriteResult<()> {
        let Some(refaced) = self.refaced.take() else {
            return Ok(());
        };
        let RefacedText {
            text,
            model,
            style,
            level,
            ..
        } = refaced;
        self.add_new(&text, &model, Some(style), Some(level))
    }

    /// The object that `glyph` is part of.
    fn object(&self, glyph: &PlacedGlyph) -> WriteResult<&'a PageObject> {
        let object = self.content.object(glyph.position.object);
        object.ok_or(WriteError::UnknownText)
    }

    /// Adds the character at `position` of the paragraph as `character`, which moved the next one by
    /// `width`. The baseline of its row is at `baseline`.
    fn add(&mut self, position: usize, character: char, width: f32, baseline: f32) {
        let edit = self.edit;
        let Some(found) = edit.text.characters.get(position) else {
            return;
        };
        let is_space = character.is_whitespace();
        let start = self.flow.text.len();
        self.flow.text.push(match character {
            _ if is_space && character != '\u{A0}' => ' ',
            _ if character.is_control() => char::REPLACEMENT_CHARACTER,
            _ => character,
        });
        let end = self.flow.text.len();
        let look = found.glyph.map_or(Look::UNCHANGED, |glyph| {
            edit.look_at(position, &glyph, self.content)
        });
        let content = match found.glyph {
            Some(glyph) => FlowContent::Kept {
                glyph,
                look,
                shift: look.scale * (glyph.start.y - baseline),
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
            width: look.scale * width,
            is_space,
            level: Some(found.level()),
        });
    }

    /// Adds the new text `text`, which looks like `model` with the changes of `style`. It is at the
    /// embedding level `level`, or that which the text around it gives it.
    fn add_new(
        &mut self,
        text: &str,
        model: &PlacedGlyph,
        style: Option<&'a CharacterStyle>,
        level: Option<Level>,
    ) -> WriteResult<()> {
        if text.is_empty() {
            return Ok(());
        }
        let object = self.object(model)?;
        let like = object.text().ok_or(WriteError::UnknownText)?;
        let to_page = object.text_to_page().ok_or(WriteError::UnknownText)?;
        let to_frame = self.edit.text.frame.transform().post_concatenated(&to_page);
        let unit = if like.is_horizontal() {
            Point::new(1.0, 0.0)
        } else {
            Point::new(0.0, -1.0)
        };
        let scale = to_frame.linear().map_point(unit).x;
        let size = object.font_size().unwrap_or_default();
        let look = style.map_or(Look::UNCHANGED, |style| style.look(size));
        let shift = look.scale * self.edit.shift_of(model);
        let fonts = self.fonts_like(like, style)?;
        for FontRun { font, text } in fonts.choose(text, self.context.assets)? {
            let run = NewRun {
                fonts: fonts.clone(),
                font,
                model: *model,
                look,
                shift,
                scale: look.scale * scale,
            };
            for part in text.measured_parts() {
                self.add_part(part, &run, level)?;
            }
            self.flow.runs.push(run);
        }
        Ok(())
    }

    /// Adds `part` of the text of `run`, which becomes the last one.
    fn add_part(&mut self, part: &str, run: &NewRun<'_>, level: Option<Level>) -> WriteResult<()> {
        let is_space = part.chars().all(char::is_whitespace);
        let is_right_to_left =
            level.map_or_else(|| part.is_right_to_left(), |level| level.is_rtl());
        let direction = run.fonts.direction(is_right_to_left);
        let prepared = run
            .fonts
            .prepare(&run.font, part, direction, self.context.assets)?;
        let is_gap = !prepared.content.shows_glyphs();
        let start = self.flow.text.len();
        self.flow.text.push_str(part);
        self.flow.clusters.push(FlowCluster {
            content: if is_gap {
                FlowContent::Gap
            } else {
                FlowContent::New(self.flow.runs.len())
            },
            range: start..self.flow.text.len(),
            width: if is_gap || (is_space && self.edit.has_widened_spaces) {
                run.look.scale * self.space
            } else {
                prepared.width * run.scale
            },
            is_space,
            level,
        });
        Ok(())
    }

    /// The fonts for new text that looks like `like` with the changes of `style`.
    fn fonts_like(
        &mut self,
        like: &'a TextObject,
        style: Option<&CharacterStyle>,
    ) -> WriteResult<ReplacementFonts<'a>> {
        let content = self.content;
        let fallback = self.edit.fallback;
        let fonts = self.context.replacement_fonts(
            &content.stream.operators,
            like,
            like.parameters.font_size,
            fallback,
        )?;
        let Some(face) = style.and_then(|style| style.face) else {
            return Ok(fonts);
        };
        let page_fonts = self
            .page_fonts
            .get_or_insert_with(|| PageFont::list(content));
        Ok(fonts.in_face(face, page_fonts, fallback))
    }
}

/// Division of new text into parts that are measured one by one.
trait MeasuredText {
    /// The words whose letters are joined, and the other characters with the marks on them.
    fn measured_parts(&self) -> impl Iterator<Item = &str>;

    /// Whether the first character that has a direction is read from right to left.
    fn is_right_to_left(&self) -> bool;
}

impl MeasuredText for str {
    fn measured_parts(&self) -> impl Iterator<Item = &str> {
        let mut rest = self;
        std::iter::from_fn(move || {
            let first = rest.chars().next()?;
            let length = if first.joins_neighbors() {
                let mut others = rest.char_indices();
                let end = others.find(|(_, character)| !character.joins_neighbors());
                end.map_or(rest.len(), |(end, _)| end)
            } else {
                rest.cluster_len()
            };
            let (part, others) = rest.split_at_checked(length)?;
            rest = others;
            Some(part)
        })
    }

    fn is_right_to_left(&self) -> bool {
        let mut directions = self
            .chars()
            .filter_map(|character| match bidi_class(character) {
                BidiClass::L => Some(false),
                BidiClass::R | BidiClass::AL => Some(true),
                _ => None,
            });
        directions.next().unwrap_or(false)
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

    /// The characters of `row` from the first to the last one that has a direction of its own.
    fn directed_text(&self, row: &ParagraphRow) -> Range<usize> {
        let characters = self.text.characters.get(row.characters.clone());
        let characters = characters.unwrap_or_default();
        let has_direction = |found: &ParagraphCharacter| {
            matches!(
                bidi_class(found.character),
                BidiClass::L | BidiClass::R | BidiClass::AL | BidiClass::EN | BidiClass::AN
            )
        };
        let first = characters.iter().position(has_direction);
        let last = characters.iter().rposition(has_direction);
        let start = row.characters.start;
        let Some((first, last)) = first.zip(last) else {
            return start..start;
        };
        start.saturating_add(first)..start.saturating_add(last).saturating_add(1)
    }

    /// How far each character of the row with this `index` moved the one on its right; `None` for a
    /// gap at an end of the row.
    fn row_widths(&self, index: usize) -> Vec<Option<f32>> {
        let ParagraphText {
            rows, characters, ..
        } = &self.text;
        let Some(row) = rows.get(index) else {
            return Vec::new();
        };
        let order = self.text.visual_order(index);
        let mut widths = vec![None; row.characters.len()];
        for (place, position) in order.iter().enumerate() {
            let Some(found) = characters.get(*position) else {
                continue;
            };
            let glyph = |position: &usize| characters.get(*position)?.glyph;
            let following = order.get(place.saturating_add(1)..).unwrap_or_default();
            let next = following.iter().filter_map(glyph).find(|next| {
                let own = found.glyph;
                own.is_none_or(|own| own.position != next.position)
            });
            // Gaps have a width of their own.
            let is_before_gap = following.first().is_some_and(|next| glyph(next).is_none());
            let width = match found.glyph {
                Some(own) if is_before_gap => Some(own.end.x - own.start.x),
                Some(own) => Some(next.map_or(own.end.x, |next| next.start.x) - own.start.x),
                None => {
                    let before = order.get(..place).unwrap_or_default().iter().rev();
                    let before = before.filter_map(glyph).next();
                    before
                        .zip(next)
                        .map(|(before, next)| next.start.x - before.end.x)
                }
            };
            let index = position.saturating_sub(row.characters.start);
            if let Some(slot) = widths.get_mut(index) {
                *slot = width;
            }
        }
        widths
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
        let text = self.text.row_text(index)?;
        let order = self.text.visual_order(index).into_iter();
        let shown = order.filter(|position| text.contains(position));
        let characters: Vec<_> = shown
            .filter_map(|position| self.text.characters.get(position))
            .collect();
        let words = characters.split(|found| found.character.is_whitespace());
        // Several spaces in a row have nothing between them.
        let words: Vec<_> = words
            .filter_map(|word| {
                let glyph = |found: &&ParagraphCharacter| found.glyph;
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
