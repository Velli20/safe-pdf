//! Changed paragraphs, broken into rows again.

use std::{collections::BTreeMap, ops::Range};

use pdf_graphics::{TextAlignment, point::Point, transform::Transform};
use pdf_page_content::{GlyphPosition, PageContent, PageObjectId, PlacedGlyph};

use crate::{
    error::{WriteError, WriteResult},
    layout_character::SOFT_HYPHEN,
    layout_line::LineSpan,
    layout_line_filler::{LineFiller, MeasuredCluster},
    paragraph_edit::{ParagraphEdit, ReadingDirection, RowArea},
    paragraph_flow::{FlowContent, ParagraphFlow},
    paragraph_row::{FlowRow, NewPart, RowPart},
    paragraph_style::Look,
    placed_text::{ObjectLayout, PlacedContent, PlacedText},
    row_baselines::RowBaselines,
    text_rewriter::RewriteContext,
};

/// How far glyphs that keep their distance can seem to move apart by rounding, in points.
const ROUNDING: f32 = 0.002;

/// Lays out a changed paragraph.
pub(crate) struct ParagraphReflow<'a> {
    /// The content it is in.
    content: &'a PageContent,
    /// The paragraph and its changes.
    edit: &'a ParagraphEdit,
    /// Maps the frame of the paragraph to page space.
    to_page: Transform,
    /// The rows from the first to the last one whose text is placed again.
    changed: Range<usize>,
    /// The new text of its objects.
    layouts: BTreeMap<PageObjectId, Vec<PlacedText>>,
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
            changed: edit.changed_rows(),
            layouts: BTreeMap::new(),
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
        let start = self.changed.start;
        let edit = self.edit;
        let mut baselines = RowBaselines::new(&edit.text.rows, edit.spacing);
        for index in 0..start {
            self.move_row(index, baselines.next(Look::UNCHANGED.scale));
        }
        if start == edit.text.rows.len() {
            return self.finish();
        }

        let flow = ParagraphFlow::read(self.content, edit, start, context)?;
        let lines = if edit.breaks_lines() {
            self.fill(&flow)?
        } else {
            flow.unchanged_lines(edit)
        };
        let resumed = self.resumed_row(&flow, &lines);
        self.clear_rows(start..resumed.row);
        for (mut span, index) in lines.into_iter().take(resumed.line).zip(start..) {
            // Spaces that the next row starts with stay with it.
            span.range.end = span.range.end.min(resumed.first);
            let row = flow.row(&span, context)?;
            let baseline = baselines.next(row.largest_scale());
            if index == 0 {
                self.move_marker(baseline);
            }
            self.place_row(row, &span, index, baseline);
        }
        for index in resumed.row..edit.text.rows.len() {
            self.move_row(index, baselines.next(Look::UNCHANGED.scale));
        }
        self.finish()
    }

    /// Divides `flow` into lines.
    fn fill(&self, flow: &ParagraphFlow<'_>) -> WriteResult<Vec<LineSpan>> {
        let RowArea { start, end } = self.edit.area;
        let width = if end > start {
            end - start
        } else {
            f32::INFINITY
        };
        let indent = self.row_start(self.changed.start) - start;
        let clusters = flow.clusters.iter().map(|cluster| MeasuredCluster {
            start: cluster.range.start,
            width: if cluster.is_space {
                cluster.width * self.edit.narrowest_space
            } else {
                cluster.width
            },
        });
        let clusters: Vec<_> = clusters.collect();
        let lines = LineFiller::new(&flow.text, width, indent).fill(&clusters, |position| {
            Ok(flow.hyphen_at(position).map_or(0.0, |hyphen| hyphen.width))
        })?;
        Ok(lines.into_iter().map(|line| line.span).collect())
    }

    /// The row after the changes from which on `lines`, those of `flow`, start as before.
    fn resumed_row(&self, flow: &ParagraphFlow<'_>, lines: &[LineSpan]) -> ResumedRow {
        // All rows move along when the alignment changes, up to the end of the text.
        let lines_to_compare = if self.edit.changes_alignment {
            &[]
        } else {
            lines
        };
        let resumed = lines_to_compare
            .iter()
            .enumerate()
            .find_map(|(index, line)| {
                let start = line.range.start;
                let mut rows = flow.row_starts.iter();
                let same =
                    rows.find(|same| same.row >= self.changed.end && same.position == start)?;
                Some(ResumedRow {
                    line: index,
                    row: same.row,
                    first: same.first,
                })
            });
        resumed.unwrap_or(ResumedRow {
            line: lines.len(),
            row: self.edit.text.rows.len(),
            first: flow.text.len(),
        })
    }

    /// Where the row with this `index` starts in the direction of reading, unless it is set against
    /// its end or center. The first changed one starts where it did.
    fn row_start(&self, index: usize) -> f32 {
        let edit = self.edit;
        // The place of a row that was not set against its start says nothing about an indent.
        let is_against_start =
            !matches!(edit.alignment, TextAlignment::Center | TextAlignment::End)
                && !edit.was_centered;
        let row = edit.text.row_area(index);
        row.filter(|_| is_against_start && index == self.changed.start)
            .map_or(edit.area.start, |row| row.start)
    }

    /// Removes the text of `rows` until it is placed again.
    fn clear_rows(&mut self, rows: Range<usize>) {
        let text = &self.edit.text;
        for row in text.rows.get(rows).unwrap_or_default() {
            let characters = text.characters.get(row.characters.clone());
            let characters = characters.unwrap_or_default().iter();
            for glyph in characters.filter_map(|found| found.glyph) {
                self.layouts.entry(glyph.position.object).or_default();
            }
        }
    }

    /// Moves the row with this `index`, whose text stays on it, so that its baseline is at
    /// `baseline`.
    fn move_row(&mut self, index: usize, baseline: f32) {
        let edit = self.edit;
        let Some(row) = edit.text.rows.get(index) else {
            return;
        };
        let distance = baseline - row.baseline;
        if distance != 0.0 || edit.restyles_row(index) {
            self.move_characters(edit.text.visual_order(index), distance);
        }
    }

    /// Moves the list marker along with the first row, which gets the baseline `baseline`.
    fn move_marker(&mut self, baseline: f32) {
        let text = &self.edit.text;
        let before = text.rows.first().map_or(baseline, |row| row.baseline);
        self.move_characters(0..text.text_start, baseline - before);
    }

    /// Moves the characters with these `indices`, which come from left to right, across the rows by
    /// `distance`.
    fn move_characters(&mut self, indices: impl IntoIterator<Item = usize>, distance: f32) {
        let edit = self.edit;
        for index in indices {
            let found = edit.text.characters.get(index);
            if let Some(glyph) = found.and_then(|found| found.glyph) {
                let look = edit.look_at(index, &glyph, self.content);
                let start = Point::new(glyph.start.x, glyph.start.y + distance);
                self.keep(&glyph, look, start);
            }
        }
    }

    /// Places `row`, which `line` became, as the one with this `index` on `baseline`.
    fn place_row(&mut self, mut row: FlowRow<'_>, line: &LineSpan, index: usize, baseline: f32) {
        let RowArea { start: left, end } = self.edit.area;
        let width = row.visible_width();
        let first = self.row_start(index);
        let start = match self.edit.alignment {
            TextAlignment::Center => f32::midpoint(left, end) - width / 2.0,
            TextAlignment::End => end - width,
            _ => first,
        };
        let free = end - first - width;
        let is_justified = self.edit.alignment == TextAlignment::Justify;
        // The last row is only filled when its spaces have to be narrower.
        if is_justified && free.is_finite() && (free < 0.0 || !line.is_last) {
            row.widen_spaces(free);
        }

        let mut x = if self.edit.text.is_right_to_left {
            let hanging: f32 = row.hanging.iter().map(|part| part.width).sum();
            -(start + row.visible_width() + hanging)
        } else {
            start
        };
        for RowPart { content, width, .. } in row.into_visual_order() {
            match content {
                FlowContent::Kept { glyph, look, shift } => {
                    self.keep(&glyph, look, Point::new(x, baseline + shift));
                }
                FlowContent::New(NewPart { run, text }) => {
                    let start = Point::new(x, baseline + run.shift);
                    let start = self.to_page.map_point(start);
                    let parts = self.layouts.entry(run.model.position.object).or_default();
                    parts.push(PlacedText {
                        content: PlacedContent::New(text),
                        start,
                        scale: run.look.scale,
                        color: run.look.color.cloned(),
                    });
                }
                FlowContent::Gap => {}
            }
            x += width;
        }
    }

    /// Shows `glyph` with the changes of `look` so that it starts at `start` in the frame of the
    /// paragraph.
    fn keep(&mut self, glyph: &PlacedGlyph, look: Look<'_>, start: Point) {
        let GlyphPosition {
            object,
            glyph: index,
        } = glyph.position;
        let end = index.saturating_add(1);
        let origin = self.to_page.map_point(glyph.start);
        let start = self.to_page.map_point(start);
        let parts = self.layouts.entry(object).or_default();
        if let Some(before) = parts.last_mut()
            && before.is_continued_by(glyph, look, origin, start)
            && let PlacedContent::Kept { glyphs, .. } = &mut before.content
        {
            glyphs.end = end;
            return;
        }
        parts.push(PlacedText {
            content: PlacedContent::Kept {
                glyphs: index..end,
                origin,
            },
            start,
            scale: look.scale,
            color: look.color.cloned(),
        });
    }

    /// The layouts of the objects that are not shown as before.
    fn finish(self) -> WriteResult<BTreeMap<PageObjectId, ObjectLayout>> {
        let mut layouts = BTreeMap::new();
        for (id, parts) in self.layouts {
            let object = self.content.object(id).ok_or(WriteError::UnknownText)?;
            let text = object.text().ok_or(WriteError::UnknownText)?;
            let mut kept = 0_usize;
            let mut is_moved = parts.len() != 1;
            let mut has_new = false;
            for part in &parts {
                match &part.content {
                    PlacedContent::Kept { glyphs, origin } => {
                        kept = kept.saturating_add(glyphs.len());
                        let distance = (part.start.x - origin.x).hypot(part.start.y - origin.y);
                        is_moved |= distance > ROUNDING || !part.keeps_look();
                    }
                    PlacedContent::New(_) => has_new = true,
                }
            }
            let changes_text = has_new || kept != text.glyphs.len();
            if !changes_text && !is_moved {
                continue;
            }
            let layout = ObjectLayout {
                parts,
                changes_text,
            };
            layout.check_visible(object)?;
            layouts.insert(id, layout);
        }
        Ok(layouts)
    }
}

impl PlacedText {
    /// Whether `glyph`, which was at `origin` in page space and is shown at `start` with the changes
    /// of `look`, follows its last glyph as before.
    fn is_continued_by(
        &self,
        glyph: &PlacedGlyph,
        look: Look<'_>,
        origin: Point,
        start: Point,
    ) -> bool {
        let PlacedContent::Kept {
            glyphs,
            origin: first,
        } = &self.content
        else {
            return false;
        };
        let index = glyph.position.glyph;
        // Several characters can share a glyph.
        if glyphs.end != index && glyphs.end != index.saturating_add(1) {
            return false;
        }
        if self.scale != look.scale || self.color.as_ref() != look.color {
            return false;
        }
        let place = self.place(*first, origin);
        (place.x - start.x).hypot(place.y - start.y) <= ROUNDING
    }
}

impl ParagraphFlow<'_> {
    /// The lines of the text of `edit` with what is on each now.
    fn unchanged_lines(&self, edit: &ParagraphEdit) -> Vec<LineSpan> {
        let rows = self.row_starts.iter().enumerate();
        rows.map(|(index, row)| {
            let next = self.row_starts.get(index.saturating_add(1));
            let start = if index == 0 { 0 } else { row.position };
            let end = next.map_or(self.text.len(), |next| next.position);
            let is_divided = edit
                .text
                .rows
                .get(row.row)
                .is_some_and(|row| row.is_hyphenated);
            let hyphen = if is_divided {
                SOFT_HYPHEN.len_utf8()
            } else {
                0
            };
            LineSpan {
                range: start..end.saturating_sub(hyphen),
                is_hyphenated: is_divided,
                is_last: next.is_none() || edit.keeps_break_after(row.row),
            }
        })
        .collect()
    }
}
