//! Changed paragraphs, broken into rows again.

use std::{collections::BTreeMap, ops::Range};

use pdf_graphics::{
    TextAlignment, geometry::Translate, point::Point, rect::Rect, transform::Transform,
};
use pdf_page_content::{
    GlyphPosition, PageContent, PageObject, PageObjectId, PlacedGlyph, TextGlyph, TextObject,
};

use crate::{
    error::{WriteError, WriteResult},
    layout_character::SOFT_HYPHEN,
    layout_line::LineSpan,
    layout_line_filler::{FilledLine, LineFiller},
    paragraph_edit::{EditableParagraph, ParagraphEdit},
    paragraph_flow::{FlowBuilder, FlowContent, InsertedText, NewRun, ParagraphFlow},
    placed_text::{ObjectLayout, PlacedContent, PlacedText},
    replacement_fonts::PreparedText,
    text_rewriter::RewriteContext,
};

/// How far glyphs that keep their distance can seem to move apart by rounding, in points.
const ROUNDING: f32 = 0.002;
/// How far text can reach out of its clip, in fractions of the font size, if it did not before.
/// Clips are often drawn tightly around lines.
const LARGEST_OVERFLOW: f32 = 0.15;
/// The height of most letters, in fractions of the font size.
const LETTER_HEIGHT: f32 = 0.7;

/// Lays out a changed paragraph.
pub(crate) struct ParagraphReflow<'a> {
    /// The content it is in.
    content: &'a PageContent,
    /// The paragraph and its changes.
    edit: &'a ParagraphEdit,
    /// Maps the frame of the paragraph to page space.
    to_page: Transform,
    /// The new layout of its objects.
    layouts: BTreeMap<PageObjectId, ObjectLayout>,
    /// The kept glyphs that were placed last.
    moved: Option<MovedGlyphs>,
}

/// Neighboring glyphs that move by the same distance.
struct MovedGlyphs {
    /// The object they belong to.
    object: PageObjectId,
    /// The distance, in the frame of the paragraph.
    distance: Point,
}

/// Part of a row under construction.
struct RowPart {
    /// What it shows.
    content: RowContent,
    /// How far it moves what follows, in points.
    width: f32,
    /// Whether it is a space.
    is_space: bool,
}

/// What a part of a row shows.
enum RowContent {
    /// A glyph of the paragraph.
    Kept {
        /// The glyph.
        glyph: PlacedGlyph,
        /// How far across the rows it is from the baseline.
        shift: f32,
    },
    /// New text.
    New {
        /// The index of its run.
        run: usize,
        /// The text.
        text: PreparedText,
    },
    /// Nothing.
    Gap,
}

impl<'a> ParagraphReflow<'a> {
    /// Prepares to lay out the paragraph of `edit`, which is part of `content`.
    ///
    /// # Errors
    /// Fails when its coordinate system is not usable.
    pub(crate) fn new(content: &'a PageContent, edit: &'a ParagraphEdit) -> WriteResult<Self> {
        let to_page = edit.text.frame.transform().try_inverse();
        Ok(Self {
            content,
            edit,
            to_page: to_page.map_err(|_| WriteError::UnusableTransform)?,
            layouts: BTreeMap::new(),
            moved: None,
        })
    }

    /// The new layout of the objects that change.
    ///
    /// # Errors
    /// Fails when no font can draw new text, or text would leave the clip it is drawn in.
    pub(crate) fn lay_out(
        mut self,
        context: &mut RewriteContext<'_>,
    ) -> WriteResult<BTreeMap<PageObjectId, ObjectLayout>> {
        let changed = self.changed_rows().ok_or(WriteError::UnknownText)?;
        let flow = self.flow(changed.start, context)?;
        let lines = self.fill(&flow, changed.start)?;
        // Rows after the change stay as they are from where one starts as before.
        let resumed = lines.iter().enumerate().find_map(|(index, line)| {
            let start = line.span.range.start;
            let mut rows = flow.row_starts.iter();
            let same = rows.find(|same| same.row >= changed.end && same.position == start)?;
            Some(ResumedRow {
                line: index,
                row: same.row,
                first: same.first,
            })
        });
        let row_count = self.edit.text.rows.len();
        let resumed = resumed.unwrap_or(ResumedRow {
            line: lines.len(),
            row: row_count,
            first: flow.text.len(),
        });

        self.clear_rows(changed.start..resumed.row);
        if changed.start == 0 {
            self.move_characters(0..self.edit.text.text_start, 0.0);
        }
        let mut index = changed.start;
        for FilledLine { mut span, .. } in lines.into_iter().take(resumed.line) {
            // Spaces that the next row starts with stay with it.
            span.range.end = span.range.end.min(resumed.first);
            self.place_line(&flow, &span, index, changed.start, context)?;
            index = index.saturating_add(1);
        }
        if index != resumed.row {
            for row in resumed.row..row_count {
                let Some(moved) = self.edit.text.rows.get(row) else {
                    break;
                };
                self.move_characters(
                    moved.characters.clone(),
                    self.baseline(index) - moved.baseline,
                );
                index = index.saturating_add(1);
            }
        }
        self.finish()
    }

    /// The rows from the first to the last changed one.
    fn changed_rows(&self) -> Option<Range<usize>> {
        let first = self.edit.changes.first()?.characters.start;
        let last = &self.edit.changes.last()?.characters;
        let last = last.end.saturating_sub(1).max(last.start);
        let rows = &self.edit.text.rows;
        // The space between two rows belongs to the first one, unless text is inserted there.
        let row_of = |character: usize| {
            let after = rows.partition_point(|row| row.characters.start <= character);
            after.saturating_sub(1)
        };
        Some(row_of(first)..row_of(last).saturating_add(1))
    }

    /// The text from the row `first` on, after the changes.
    fn flow<'c, 'f>(
        &self,
        first: usize,
        context: &mut RewriteContext<'c>,
    ) -> WriteResult<ParagraphFlow<'f>>
    where
        'a: 'f,
        'c: 'f,
    {
        let (content, edit) = (self.content, self.edit);
        let mut builder = FlowBuilder::new(edit);
        for row in first..edit.text.rows.len() {
            builder.add_row(row, |builder, InsertedText { text: new, model }| {
                if new.is_empty() {
                    return Ok(());
                }
                let object = content.object(model.position.object);
                let object = object.ok_or(WriteError::UnknownText)?;
                let text = object.text().ok_or(WriteError::UnknownText)?;
                let to_page = object.text_to_page().ok_or(WriteError::UnknownText)?;
                let to_frame = edit.text.frame.transform().post_concatenated(&to_page);
                let fonts = context.replacement_fonts(
                    &content.stream.operators,
                    text,
                    text.parameters.font_size,
                    edit.fallback,
                )?;
                let runs = fonts.choose(new, context.assets)?;
                let describe = |font| NewRun {
                    fonts: fonts.clone(),
                    font,
                    model,
                    shift: edit.shift_of(&model),
                    scale: to_frame.sx,
                };
                builder.add_new(runs, describe, context.assets)
            })?;
        }
        Ok(builder.flow)
    }

    /// Divides `flow`, which starts with the row `first`, into lines.
    fn fill(&self, flow: &ParagraphFlow<'_>, first: usize) -> WriteResult<Vec<FilledLine>> {
        let width = self.edit.right - self.edit.left;
        let width = if width > 0.0 { width } else { f32::INFINITY };
        let indent = self.row_start(first, first) - self.edit.left;
        LineFiller::new(&flow.text, width, indent).fill(&flow.measured, |hyphen| {
            let cluster = flow.clusters.get(flow.cluster_at(hyphen));
            Ok(match cluster.map(|cluster| cluster.content) {
                Some(FlowContent::Kept { glyph, .. }) => glyph.end.x - glyph.start.x,
                _ => 0.0,
            })
        })
    }

    /// Where the row with this `index` starts, unless it is set against its end or center. The row
    /// `first` was changed first, and starts where it did.
    fn row_start(&self, index: usize, first: usize) -> f32 {
        let is_against_start = !matches!(
            self.edit.alignment,
            TextAlignment::Center | TextAlignment::End | TextAlignment::Right
        );
        let extent = self.edit.text.row_extent(index);
        extent
            .filter(|_| is_against_start && index == first)
            .map_or(self.edit.left, |extent| extent.start)
    }

    /// The baseline of the row with this `index`, which can be after the last one.
    fn baseline(&self, index: usize) -> f32 {
        let rows = &self.edit.text.rows;
        if let Some(row) = rows.get(index) {
            return row.baseline;
        }
        let last = rows.last().map_or(0.0, |row| row.baseline);
        let added = rows.len()..=index;
        last + added.map(|_| self.edit.line_spacing).sum::<f32>()
    }

    /// Removes the text of `rows` until it is placed again.
    fn clear_rows(&mut self, rows: Range<usize>) {
        let text = &self.edit.text;
        for row in text.rows.get(rows).unwrap_or_default() {
            let characters = text.characters.get(row.characters.clone());
            for found in characters.unwrap_or_default() {
                if let Some(glyph) = found.glyph {
                    self.layouts.entry(glyph.position.object).or_default();
                }
            }
        }
    }

    /// Moves `characters` across the rows by `distance`.
    fn move_characters(&mut self, characters: Range<usize>, distance: f32) {
        let text = &self.edit.text;
        for found in text.characters.get(characters).unwrap_or_default() {
            if let Some(glyph) = &found.glyph {
                self.keep(glyph, Point::new(0.0, distance));
            }
        }
    }

    /// Places the part `line` of `flow` in the row with this `index`. The row `first` was changed
    /// first.
    fn place_line(
        &mut self,
        flow: &ParagraphFlow<'_>,
        line: &LineSpan,
        index: usize,
        first: usize,
        context: &RewriteContext<'_>,
    ) -> WriteResult<()> {
        let mut parts = flow.row_parts(line, context)?;
        let visible = parts.iter().rposition(|part| !part.is_space);
        let visible = visible.map_or(0, |last| last.saturating_add(1));
        if !line.is_last {
            // Spaces are only added between words.
            let mut index = 0_usize;
            parts.retain(|part| {
                let is_inside = index < visible;
                index = index.saturating_add(1);
                is_inside || !matches!(part.content, RowContent::New { .. })
            });
        }
        let visible = parts.get_mut(..visible).unwrap_or_default();
        let width: f32 = visible.iter().map(|part| part.width).sum();
        let (left, right) = (self.edit.left, self.edit.right);
        let start = self.row_start(index, first);
        let mut x = match self.edit.alignment {
            TextAlignment::Center => f32::midpoint(left, right) - width / 2.0,
            TextAlignment::End | TextAlignment::Right => right - width,
            _ => start,
        };
        let free = right - start - width;
        if self.edit.alignment == TextAlignment::Justify && !line.is_last && free > 0.0 {
            let mut spaces: Vec<_> = visible.iter_mut().filter(|part| part.is_space).collect();
            let count: f32 = spaces.iter().map(|_| 1.0).sum();
            for space in &mut spaces {
                space.width += free / count;
            }
        }

        let baseline = self.baseline(index);
        for part in parts {
            match part.content {
                RowContent::Kept { glyph, shift } => {
                    let distance = Point::new(x - glyph.start.x, baseline + shift - glyph.start.y);
                    self.keep(&glyph, distance);
                }
                RowContent::New { run, text } => {
                    if let Some(run) = flow.runs.get(run) {
                        self.moved = None;
                        let start = Point::new(x, baseline + run.shift);
                        let layout = self.layouts.entry(run.model.position.object);
                        layout.or_default().parts.push(PlacedText {
                            content: PlacedContent::New(text),
                            start: self.to_page.map_point(start),
                        });
                    }
                }
                RowContent::Gap => {}
            }
            x += part.width;
        }
        Ok(())
    }

    /// Shows `glyph` at a `distance` from where it is, in the frame of the paragraph.
    fn keep(&mut self, glyph: &PlacedGlyph, distance: Point) {
        let GlyphPosition {
            object,
            glyph: index,
        } = glyph.position;
        let end = index.saturating_add(1);
        let layout = self.layouts.entry(object).or_default();
        let is_together = self.moved.as_ref().is_some_and(|moved| {
            moved.object == object
                && (moved.distance.x - distance.x).abs() <= ROUNDING
                && (moved.distance.y - distance.y).abs() <= ROUNDING
        });
        if is_together
            && let Some(PlacedText {
                content: PlacedContent::Kept(range),
                ..
            }) = layout.parts.last_mut()
        {
            // Several characters can share a glyph.
            if range.end == end {
                return;
            }
            if range.end == index {
                range.end = end;
                return;
            }
        }
        let start = Point::new(glyph.start.x + distance.x, glyph.start.y + distance.y);
        layout.parts.push(PlacedText {
            content: PlacedContent::Kept(index..end),
            start: self.to_page.map_point(start),
        });
        self.moved = Some(MovedGlyphs { object, distance });
    }

    /// The layouts of the objects that are not shown as before.
    fn finish(self) -> WriteResult<BTreeMap<PageObjectId, ObjectLayout>> {
        let mut layouts = BTreeMap::new();
        for (id, mut layout) in self.layouts {
            let object = self.content.object(id).ok_or(WriteError::UnknownText)?;
            let text = object.text().ok_or(WriteError::UnknownText)?;
            let is_whole = |range: &Range<usize>| *range == (0..text.glyphs.len());
            layout.changes_text = !layout.keeps_all(text.glyphs.len());
            let is_unchanged = match layout.parts.as_slice() {
                [part] => {
                    let distance = object.distance_of(part).unwrap_or_default();
                    matches!(&part.content, PlacedContent::Kept(range) if is_whole(range))
                        && distance.x.hypot(distance.y) <= ROUNDING
                }
                _ => false,
            };
            if is_unchanged {
                continue;
            }
            if let Some(clip) = &object.clip {
                object.check_visible(text, &layout, clip)?;
            }
            layouts.insert(id, layout);
        }
        Ok(layouts)
    }
}

/// Where the rows after a change continue as before.
struct ResumedRow {
    /// The index of the line that starts with the row.
    line: usize,
    /// The index of the row among those before the change.
    row: usize,
    /// The position of the first character of the row in the text.
    first: usize,
}

impl ParagraphFlow<'_> {
    /// The index of the first cluster that starts at `position` or after it.
    fn cluster_at(&self, position: usize) -> usize {
        let clusters = &self.measured;
        clusters.partition_point(|cluster| cluster.start < position)
    }

    /// The parts that `line` consists of.
    fn row_parts(
        &self,
        line: &LineSpan,
        context: &RewriteContext<'_>,
    ) -> WriteResult<Vec<RowPart>> {
        let end = self.cluster_at(line.range.end);
        let mut parts = Vec::new();
        let mut index = self.cluster_at(line.range.start);
        while index < end {
            let Some((cluster, measured)) = self.clusters.get(index).zip(self.measured.get(index))
            else {
                break;
            };
            let next = index.saturating_add(1);
            let mut following = next;
            let content = match cluster.content {
                // A word that was divided before is whole again.
                _ if self.text_from(index, next) == SOFT_HYPHEN.encode_utf8(&mut [0; 2]) => None,
                FlowContent::Kept { glyph, shift } => Some(RowContent::Kept { glyph, shift }),
                FlowContent::Gap => Some(RowContent::Gap),
                FlowContent::New(run) => {
                    let others = self.clusters.get(next..end).unwrap_or_default().iter();
                    let same = others.take_while(|other| {
                        !cluster.is_space
                            && !other.is_space
                            && matches!(other.content, FlowContent::New(other) if other == run)
                    });
                    following = next.saturating_add(same.count());
                    let text = self.text_from(index, following);
                    let new = self.runs.get(run).ok_or(WriteError::UnknownText)?;
                    let text = new.fonts.prepare(&new.font, text, context.assets)?;
                    Some(RowContent::New { run, text })
                }
            };
            if let Some(content) = content {
                let width = match &content {
                    RowContent::New { run, text } if !cluster.is_space => {
                        let scale = self.runs.get(*run).map_or(1.0, |run| run.scale);
                        text.width * scale
                    }
                    _ => measured.width,
                };
                parts.push(RowPart {
                    content,
                    width,
                    is_space: cluster.is_space,
                });
            }
            index = following;
        }
        let hyphen = self.clusters.get(end).filter(|_| line.is_hyphenated);
        if let Some(FlowContent::Kept { glyph, shift }) = hyphen.map(|hyphen| hyphen.content) {
            parts.push(RowPart {
                content: RowContent::Kept { glyph, shift },
                width: glyph.end.x - glyph.start.x,
                is_space: false,
            });
        }
        Ok(parts)
    }

    /// The text of the clusters from `start` to `end`.
    fn text_from(&self, start: usize, end: usize) -> &str {
        let position = |index: usize| {
            let cluster = self.measured.get(index);
            cluster.map_or(self.text.len(), |cluster| cluster.start)
        };
        let range = position(start)..position(end);
        self.text.get(range).unwrap_or_default()
    }
}

impl ObjectLayout {
    /// Whether it shows all of the object's `count` glyphs and nothing else.
    fn keeps_all(&self, count: usize) -> bool {
        let mut kept = 0_usize;
        for part in &self.parts {
            match &part.content {
                PlacedContent::Kept(glyphs) => kept = kept.saturating_add(glyphs.len()),
                PlacedContent::New(_) => return false,
            }
        }
        kept == count
    }
}

/// Where parts of the text of an object are placed.
trait PlacedObject {
    /// How far `part` moves from where it was, in page space; `None` for new text.
    fn distance_of(&self, part: &PlacedText) -> Option<Point>;

    /// Fails when `layout` moves the text of the object, which is `text`, out of `clip`.
    fn check_visible(
        &self,
        text: &TextObject,
        layout: &ObjectLayout,
        clip: &Rect,
    ) -> WriteResult<()>;
}

impl PlacedObject for PageObject {
    fn distance_of(&self, part: &PlacedText) -> Option<Point> {
        let PlacedContent::Kept(glyphs) = &part.content else {
            return None;
        };
        let first = self.text()?.glyphs.get(glyphs.start)?;
        let before = self.text_to_page()?.map_point(first.offset);
        Some(Point::new(part.start.x - before.x, part.start.y - before.y))
    }

    fn check_visible(
        &self,
        text: &TextObject,
        layout: &ObjectLayout,
        clip: &Rect,
    ) -> WriteResult<()> {
        let size = self.font_size().unwrap_or_default();
        let hidden = text.glyphs.iter().filter(|glyph| glyph.is_visible());
        let hidden = hidden.map(|glyph| glyph.bounds.distance_out_of(clip));
        let most = hidden.fold(LARGEST_OVERFLOW * size, f32::max);
        let to_page = self.text_to_page().ok_or(WriteError::UnknownText)?.linear();
        for part in &layout.parts {
            let overflow = match &part.content {
                PlacedContent::Kept(glyphs) => {
                    let distance = self.distance_of(part).unwrap_or_default();
                    let glyphs = text.glyphs.get(glyphs.clone()).unwrap_or_default();
                    let visible = glyphs.iter().filter(|glyph| glyph.is_visible());
                    let overflows = visible.map(|glyph| {
                        let mut bounds = glyph.bounds;
                        bounds.translate(distance);
                        bounds.distance_out_of(clip)
                    });
                    overflows.fold(0.0, f32::max)
                }
                PlacedContent::New(new) => {
                    let height = LETTER_HEIGHT * text.parameters.font_size;
                    let mut bounds = to_page.map_rect(&Rect {
                        left: 0.0,
                        top: 0.0,
                        right: new.width,
                        bottom: height,
                    });
                    bounds.translate(part.start);
                    bounds.distance_out_of(clip)
                }
            };
            if overflow > most {
                return Err(WriteError::UneditableObject(
                    "its text would leave the area it is clipped to",
                ));
            }
        }
        Ok(())
    }
}

/// How much of an area can be seen.
trait ClippedArea {
    /// How far it reaches out of `clip` on the side where it does the most.
    fn distance_out_of(&self, clip: &Rect) -> f32;
}

impl ClippedArea for Rect {
    fn distance_out_of(&self, clip: &Rect) -> f32 {
        let area = self.normalized();
        let sides = [
            clip.left - area.left,
            clip.top - area.top,
            area.right - clip.right,
            area.bottom - clip.bottom,
        ];
        sides.into_iter().fold(0.0, f32::max)
    }
}

/// Glyphs that draw something.
trait VisibleGlyph {
    /// Whether it is not a space.
    fn is_visible(&self) -> bool;
}

impl VisibleGlyph for TextGlyph {
    fn is_visible(&self) -> bool {
        let characters = self.unicode.as_slice();
        characters.is_empty() || !characters.iter().all(|found| found.is_whitespace())
    }
}

impl ParagraphEdit {
    /// How far across the rows `glyph` is from the baseline of its row.
    fn shift_of(&self, glyph: &PlacedGlyph) -> f32 {
        let shifts = self
            .text
            .rows
            .iter()
            .map(|row| glyph.start.y - row.baseline);
        shifts
            .min_by(|a, b| a.abs().total_cmp(&b.abs()))
            .unwrap_or_default()
    }
}
