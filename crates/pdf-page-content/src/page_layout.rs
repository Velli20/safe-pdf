//! The tables of a page, and the text around them.

use std::ops::Range;

use pdf_graphics::{Bounds, LineFrame, point::Point, rect::Rect};

use crate::{
    column_builder::{DirectedRows, PlacedColumn},
    line_placement::PlacedRow,
    page_content::PageContent,
    page_object::PageObjectId,
    ruled_grid::RuledGrid,
    ruling_lines::RulingLines,
    text_line::{LineCharacter, TextLine},
    text_paragraph::TextColumn,
    text_table::{TableCell, TextTable},
};

/// The text of a page, divided into tables and columns.
#[derive(Debug, Clone, Default)]
pub struct PageLayout {
    /// The tables.
    pub tables: Vec<TextTable>,
    /// The columns of the other text, as [`PageContent::text_columns`] finds them.
    pub columns: Vec<TextColumn>,
}

impl PageContent {
    /// Finds the tables, and the columns that the other text forms. Text that cannot be seen
    /// because it is clipped is left out.
    ///
    /// Lines that continue across cells are divided between them, so indices of lines that were
    /// read before are not valid any more.
    ///
    /// Pages only place glyphs and draw lines, so this is a guess. Tables are found where lines
    /// around the cells are connected, or else where short text is aligned in several rows and
    /// drawn row by row. Without lines, a cell with several lines can become several rows, and
    /// columns less than two font sizes apart can become one. Only tables whose text runs in the
    /// direction of most of the page are found.
    pub fn divide_into_layout(&mut self) -> PageLayout {
        let main = DirectedRows::read(self).into_iter();
        let Some(frame) = main
            .max_by_key(|group| group.rows.len())
            .map(|group| group.frame)
        else {
            return PageLayout::default();
        };
        let grids = self.divide_lines_at_cells(&frame);

        let mut groups = DirectedRows::read(self);
        let mut tables = Vec::new();
        for group in &mut groups {
            group.rows.retain(|row| self.is_visible(row));
            if group.frame.is_parallel_to(&frame) {
                let ruled = grids.iter().filter_map(|grid| group.take_cells(grid));
                tables.extend(ruled);
                tables.extend(group.take_aligned_tables());
            }
        }
        PageLayout {
            tables,
            columns: DirectedRows::into_text_columns(groups),
        }
    }

    /// Whether some of `row` can be seen.
    fn is_visible(&self, row: &PlacedRow) -> bool {
        let mut lines = row.lines.iter().filter_map(|line| self.lines.get(*line));
        lines.any(|line| line.bounds.is_some())
    }

    /// Divides the lines at the borders of the ruled tables, whose grids it returns.
    fn divide_lines_at_cells(&mut self, frame: &LineFrame) -> Vec<RuledGrid> {
        let mut grids = RuledGrid::find(&RulingLines::read(self, frame));
        grids.retain(|grid| {
            let lines = self.lines.iter().map(|line| self.parts(line, grid, frame));
            let lines: Vec<_> = lines.collect();
            if !grid.is_table(&lines) {
                return false;
            }
            let divided = self.lines.iter().zip(&lines);
            let divided = divided.flat_map(|(line, parts)| match parts.as_slice() {
                [] | [_] => vec![line.clone()],
                parts => {
                    let parts = parts.iter();
                    parts
                        .filter_map(|part| line.part(part.characters.clone(), self))
                        .collect()
                }
            });
            self.lines = divided.collect();
            true
        });
        grids
    }

    /// Divides `line` where it continues in another cell of `grid`. Words are kept together.
    fn parts(&self, line: &TextLine, grid: &RuledGrid, frame: &LineFrame) -> Vec<LinePart> {
        let mut parts: Vec<LinePart> = Vec::new();
        let mut start = 0_usize;
        let words = line
            .characters
            .split_inclusive(|found| found.character.is_whitespace());
        for word in words {
            let end = start.saturating_add(word.len());
            let middle = self.area_of(word).map(|area| {
                let x = f32::midpoint(area.left, area.right);
                let y = f32::midpoint(area.top, area.bottom);
                frame.transform().map_point(Point::new(x, y))
            });
            let cell = middle.and_then(|middle| grid.cell_at(middle));
            match parts.last_mut() {
                // Spaces belong to the word before them.
                Some(part) if middle.is_none() || part.cell == cell => part.characters.end = end,
                _ => parts.push(LinePart {
                    cell,
                    characters: start..end,
                }),
            }
            start = end;
        }
        parts
    }

    /// The extent of the glyphs of `characters` in page space, without spaces.
    fn area_of(&self, characters: &[LineCharacter]) -> Option<Rect> {
        let visible = characters
            .iter()
            .filter(|found| !found.character.is_whitespace());
        let areas = visible.filter_map(|found| {
            let position = found.glyph?;
            let text = self.object(position.object)?.text()?;
            Some(text.glyphs.get(position.glyph)?.bounds)
        });
        areas.reduce(|all, area| all.union(&area))
    }
}

/// Part of a line in one cell, or outside the table.
struct LinePart {
    /// The index of the cell.
    cell: Option<usize>,
    /// The characters of the line.
    characters: Range<usize>,
}

impl TextLine {
    /// The line with only the characters `range`, as one of `content`.
    fn part(&self, range: Range<usize>, content: &PageContent) -> Option<Self> {
        let characters = self.characters.get(range)?.to_vec();
        let mut objects: Vec<PageObjectId> = characters
            .iter()
            .filter_map(|found| Some(found.glyph?.object))
            .collect();
        objects.dedup();
        let area = content.area_of(&characters);
        Some(Self {
            objects,
            bounds: area.zip(self.bounds).and_then(|(a, b)| a.intersection(&b)),
            characters,
        })
    }
}

impl RuledGrid {
    /// Whether enough of its cells have text, given the parts of all lines of the page. Those of
    /// charts are empty.
    fn is_table(&self, lines: &[Vec<LinePart>]) -> bool {
        let mut is_filled = vec![false; self.cells.len()];
        for cell in lines.iter().flatten().filter_map(|part| part.cell) {
            if let Some(is_filled) = is_filled.get_mut(cell) {
                *is_filled = true;
            }
        }
        let filled = is_filled.iter().filter(|is_filled| **is_filled).count();
        filled >= 2 && (filled >= self.columns || filled.saturating_mul(4) >= self.cells.len())
    }
}

impl DirectedRows {
    /// Takes the rows in the cells of `grid`; `None` when there are none.
    fn take_cells(&mut self, grid: &RuledGrid) -> Option<TextTable> {
        let mut texts: Vec<Vec<PlacedRow>> = Vec::new();
        texts.resize_with(grid.cells.len(), Vec::new);
        for row in std::mem::take(&mut self.rows) {
            let middle = Point::new(
                f32::midpoint(row.extent.left, row.extent.right),
                f32::midpoint(row.extent.top, row.extent.bottom),
            );
            let cell = grid.cell_at(middle);
            match cell.and_then(|cell| texts.get_mut(cell)) {
                Some(text) => text.push(row),
                None => self.rows.push(row),
            }
        }
        if texts.iter().all(Vec::is_empty) {
            return None;
        }
        let cells = grid.cells.iter().zip(texts);
        Some(TextTable {
            bounds: self.frame.quad(grid.bounds).bounds()?,
            rows: grid.rows,
            columns: grid.columns,
            is_ruled: true,
            cells: cells
                .map(|(cell, rows)| TableCell {
                    row: cell.row,
                    column: cell.column,
                    row_span: cell.row_span,
                    column_span: cell.column_span,
                    paragraphs: PlacedColumn::paragraphs_of(rows),
                })
                .collect(),
        })
    }
}
