//! Paragraphs that are joined or divided where they were found wrongly.

use pdf_graphics::{Bounds, LineFrame, rect::Rect};

use crate::{
    line_placement::PlacedRow,
    page_content::PageContent,
    paragraph_search::ParagraphId,
    text_paragraph::{TextColumn, TextParagraph},
};

/// A change to the paragraphs that [`PageContent::text_columns`] finds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParagraphCorrection {
    /// Appends the rows of one paragraph to another, whose place the result takes.
    Join {
        /// The paragraph that comes first.
        first: ParagraphId,
        /// The one that continues it. Its rows are below those of the first and run in the same
        /// direction, but it can be in another column. A column without other paragraphs is
        /// removed.
        next: ParagraphId,
    },
    /// Divides a paragraph in two, which follow each other in its column.
    Split {
        /// The paragraph.
        paragraph: ParagraphId,
        /// The index of the row that starts the second one, which is not the first row.
        row: usize,
    },
}

impl PageContent {
    /// The [`Self::text_columns`] after `corrections`, which are made in order: the paragraphs that
    /// each names are those after the ones before it. The alignment, spacing and list marker of the
    /// changed paragraphs are found again from their rows.
    ///
    /// `None` when a correction names something that is not there or joins paragraphs that do not
    /// follow each other.
    #[must_use]
    pub fn corrected_columns(
        &self,
        corrections: &[ParagraphCorrection],
    ) -> Option<Vec<TextColumn>> {
        let mut columns = self.text_columns();
        for correction in corrections {
            match *correction {
                ParagraphCorrection::Join { first, next } => {
                    self.join_paragraphs(&mut columns, first, next)?;
                }
                ParagraphCorrection::Split { paragraph, row } => {
                    let column = columns.get_mut(paragraph.column)?;
                    self.split_paragraph(column, paragraph.index, row)?;
                }
            }
        }
        for column in &mut columns {
            column.bounds = column.paragraphs.bounds()?;
        }
        Some(columns)
    }

    /// Appends the rows of the paragraph `next` of `columns` to `first`.
    fn join_paragraphs(
        &self,
        columns: &mut Vec<TextColumn>,
        first: ParagraphId,
        next: ParagraphId,
    ) -> Option<()> {
        if first == next {
            return None;
        }
        let paragraph = columns.get(first.column)?.paragraphs.get(first.index)?;
        let mut rows = paragraph.rows.clone();
        let continued = columns.get(next.column)?.paragraphs.get(next.index)?;
        rows.extend_from_slice(&continued.rows);
        let joined = self.paragraph_of(&rows)?;

        let column = columns.get_mut(first.column)?;
        *column.paragraphs.get_mut(first.index)? = joined;
        let source = columns.get_mut(next.column)?;
        source.paragraphs.remove(next.index);
        if source.paragraphs.is_empty() {
            columns.remove(next.column);
        }
        Some(())
    }

    /// Divides the paragraph of `column` with this `index` before `row`.
    fn split_paragraph(&self, column: &mut TextColumn, index: usize, row: usize) -> Option<()> {
        let divided = column.paragraphs.get_mut(index)?;
        let (before, after) = divided.rows.split_at_checked(row)?;
        let after = self.paragraph_of(after)?;
        *divided = self.paragraph_of(before)?;
        column.paragraphs.insert(index.checked_add(1)?, after);
        Some(())
    }

    /// The paragraph of `rows`, given by the indices of their lines; `None` when they are not below
    /// each other or run in different directions.
    fn paragraph_of(&self, rows: &[Vec<usize>]) -> Option<TextParagraph> {
        let first = self.lines.get(*rows.first()?.first()?)?;
        let frame = first.longest_text(self)?.text_frame()?;
        let rows = rows.iter().map(|lines| self.placed_row(lines, &frame));
        let rows = rows.collect::<Option<Vec<_>>>()?;
        if !rows.is_sorted_by(|row, next| row.baseline < next.baseline) {
            return None;
        }
        TextParagraph::of_rows(rows)
    }

    /// The row that `lines` form in `frame`.
    fn placed_row(&self, lines: &[usize], frame: &LineFrame) -> Option<PlacedRow> {
        let parts = lines.iter().map(|index| {
            let longest = self.lines.get(*index)?.longest_text(self)?;
            if !longest.text_frame()?.is_parallel_to(frame) {
                return None;
            }
            PlacedRow::of_line(self, *index, longest, frame)
        });
        let mut parts = parts.collect::<Option<Vec<_>>>()?;
        parts.sort_by(|a, b| a.extent.left.total_cmp(&b.extent.left));
        parts.into_iter().reduce(PlacedRow::join)
    }
}

impl Bounds for TextParagraph {
    fn bounds(&self) -> Option<Rect> {
        Some(self.bounds)
    }
}
