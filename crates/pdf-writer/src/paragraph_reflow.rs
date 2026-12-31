//! Changed paragraphs, broken into rows again.

use std::{collections::BTreeMap, ops::Range};

use pdf_graphics::{TextAlignment, point::Point, transform::Transform};
use pdf_page_content::{GlyphPosition, PageContent, PageObjectId, PlacedGlyph};

use crate::{
    error::{WriteError, WriteResult},
    layout_line::LineSpan,
    layout_line_filler::{FilledLine, LineFiller, MeasuredCluster},
    paragraph_edit::{ParagraphEdit, RowArea},
    paragraph_flow::{FlowContent, ParagraphFlow},
    paragraph_row::{NewPart, RowPart},
    placed_text::{ObjectLayout, PlacedContent, PlacedText},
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
    /// The rows from the first to the last changed one.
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
            changed: edit.changed_rows().ok_or(WriteError::UnknownText)?,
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
        let flow = ParagraphFlow::read(self.content, self.edit, start, context)?;
        let lines = self.fill(&flow)?;
        let resumed = self.resumed_row(&flow, &lines);

        self.clear_rows(start..resumed.row);
        if start == 0 {
            self.move_characters(0..self.edit.text.text_start, 0.0);
        }
        let mut index = start;
        for FilledLine { mut span, .. } in lines.into_iter().take(resumed.line) {
            // Spaces that the next row starts with stay with it.
            span.range.end = span.range.end.min(resumed.first);
            self.place_line(&flow, &span, index, context)?;
            index = index.saturating_add(1);
        }
        if index != resumed.row {
            let rows = self.edit.text.rows.iter().skip(resumed.row);
            for (row, index) in rows.zip(index..) {
                let distance = self.baseline(index) - row.baseline;
                self.move_characters(row.characters.clone(), distance);
            }
        }
        self.finish()
    }

    /// Divides `flow` into lines.
    fn fill(&self, flow: &ParagraphFlow<'_>) -> WriteResult<Vec<FilledLine>> {
        let RowArea { left, right } = self.edit.area;
        let width = if right > left {
            right - left
        } else {
            f32::INFINITY
        };
        let indent = self.row_start(self.changed.start) - left;
        let clusters = flow.clusters.iter().map(|cluster| MeasuredCluster {
            start: cluster.range.start,
            width: cluster.width,
        });
        let clusters: Vec<_> = clusters.collect();
        LineFiller::new(&flow.text, width, indent).fill(&clusters, |position| {
            Ok(flow.hyphen_at(position).map_or(0.0, |hyphen| hyphen.width))
        })
    }

    /// The row after the changes from which on `lines`, those of `flow`, start as before.
    fn resumed_row(&self, flow: &ParagraphFlow<'_>, lines: &[FilledLine]) -> ResumedRow {
        let resumed = lines.iter().enumerate().find_map(|(index, line)| {
            let start = line.span.range.start;
            let mut rows = flow.row_starts.iter();
            let same = rows.find(|same| same.row >= self.changed.end && same.position == start)?;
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

    /// Where the row with this `index` starts, unless it is set against its end or center. The
    /// first changed one starts where it did.
    fn row_start(&self, index: usize) -> f32 {
        let is_against_start = !matches!(
            self.edit.alignment,
            TextAlignment::Center | TextAlignment::End
        );
        let extent = self.edit.text.row_extent(index);
        extent
            .filter(|_| is_against_start && index == self.changed.start)
            .map_or(self.edit.area.left, |extent| extent.start)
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
            let characters = characters.unwrap_or_default().iter();
            for glyph in characters.filter_map(|found| found.glyph) {
                self.layouts.entry(glyph.position.object).or_default();
            }
        }
    }

    /// Moves `characters` across the rows by `distance`.
    fn move_characters(&mut self, characters: Range<usize>, distance: f32) {
        let characters = self.edit.text.characters.get(characters);
        let characters = characters.unwrap_or_default().iter();
        for glyph in characters.filter_map(|found| found.glyph) {
            self.keep(&glyph, Point::new(0.0, distance));
        }
    }

    /// Places the part `line` of `flow` in the row with this `index`.
    fn place_line(
        &mut self,
        flow: &ParagraphFlow<'_>,
        line: &LineSpan,
        index: usize,
        context: &RewriteContext<'_>,
    ) -> WriteResult<()> {
        let mut visible = flow.row_parts(line, context)?;
        let last = visible.iter().rposition(|part| !part.is_space);
        let mut hanging = visible.split_off(last.map_or(0, |last| last.saturating_add(1)));
        if !line.is_last {
            // Spaces are only added between words.
            hanging.retain(|part| !matches!(part.content, FlowContent::New(_)));
        }
        let width: f32 = visible.iter().map(|part| part.width).sum();
        let RowArea { left, right } = self.edit.area;
        let start = self.row_start(index);
        let mut x = match self.edit.alignment {
            TextAlignment::Center => f32::midpoint(left, right) - width / 2.0,
            TextAlignment::End => right - width,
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
        for RowPart { content, width, .. } in visible.into_iter().chain(hanging) {
            match content {
                FlowContent::Kept { glyph, shift } => {
                    let distance = Point::new(x - glyph.start.x, baseline + shift - glyph.start.y);
                    self.keep(&glyph, distance);
                }
                FlowContent::New(NewPart { run, text }) => {
                    let start = Point::new(x, baseline + run.shift);
                    let parts = self.layouts.entry(run.model.position.object).or_default();
                    parts.push(PlacedText {
                        content: PlacedContent::New(text),
                        start: self.to_page.map_point(start),
                    });
                }
                FlowContent::Gap => {}
            }
            x += width;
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
        let start = Point::new(glyph.start.x + distance.x, glyph.start.y + distance.y);
        let distance = self.to_page.map_point(distance);
        let parts = self.layouts.entry(object).or_default();
        if let Some(PlacedText {
            content: PlacedContent::Kept { glyphs, distance: before },
            ..
        }) = parts.last_mut()
            && (before.x - distance.x).hypot(before.y - distance.y) <= ROUNDING
            // Several characters can share a glyph.
            && (glyphs.end == index || glyphs.end == end)
        {
            glyphs.end = end;
            return;
        }
        parts.push(PlacedText {
            content: PlacedContent::Kept {
                glyphs: index..end,
                distance,
            },
            start: self.to_page.map_point(start),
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
                    PlacedContent::Kept { glyphs, distance } => {
                        kept = kept.saturating_add(glyphs.len());
                        is_moved |= distance.x.hypot(distance.y) > ROUNDING;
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

impl ParagraphEdit {
    /// The rows from the first to the last changed one.
    fn changed_rows(&self) -> Option<Range<usize>> {
        let first = self.changes.first()?.characters.start;
        let last = &self.changes.last()?.characters;
        let last = last.end.saturating_sub(1).max(last.start);
        // The space between two rows belongs to the first one, unless text is inserted there.
        let row_of = |character: usize| {
            let rows = &self.text.rows;
            let after = rows.partition_point(|row| row.characters.start <= character);
            after.saturating_sub(1)
        };
        Some(row_of(first)..row_of(last).saturating_add(1))
    }
}
