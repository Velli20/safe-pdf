//! Blocks with known dimensions.

use crate::{
    error::{WriteError, WriteResult},
    font::FontSet,
    layout_flow::{Block, Figure},
    layout_line::Line,
    layout_line_breaking::{LineBreaker, TOLERANCE},
    layout_paragraph::Paragraph,
    layout_table_measure::MeasuredTable,
    structure_role::StructureRole,
};

/// A paragraph divided into lines.
pub(crate) struct MeasuredParagraph<'a> {
    /// The paragraph.
    pub(crate) paragraph: &'a Paragraph,
    /// Its lines.
    pub(crate) lines: Vec<Line>,
}

impl MeasuredParagraph<'_> {
    /// The height of the lines.
    pub(crate) fn lines_height(&self) -> f32 {
        self.lines.iter().map(|line| line.height).sum()
    }

    /// Whether it introduces the block after it.
    pub(crate) fn is_heading(&self) -> bool {
        matches!(
            self.paragraph.role.standard(),
            StructureRole::Heading(_) | StructureRole::Title
        )
    }

    /// The fewest lines left alone on a page.
    pub(crate) fn min_lines(&self) -> usize {
        self.paragraph.style.min_lines_together.max(1)
    }

    /// The height of the lines that have to be on the page the paragraph starts on.
    fn start_height(&self) -> f32 {
        let min_lines = self.min_lines();
        if self.lines.len() < min_lines.saturating_mul(2) {
            return self.lines_height();
        }
        self.lines
            .iter()
            .take(min_lines)
            .map(|line| line.height)
            .sum()
    }
}

/// A block with known dimensions.
pub(crate) enum MeasuredBlock<'a> {
    /// Text.
    Paragraph(MeasuredParagraph<'a>),
    /// A table.
    Table(MeasuredTable<'a>),
    /// An image.
    Figure(&'a Figure),
    /// Empty vertical space.
    Spacer(f32),
    /// The end of the page.
    PageBreak,
}

impl MeasuredBlock<'_> {
    /// The height of the whole block with the space around it.
    pub(crate) fn height(&self) -> f32 {
        match self {
            Self::Paragraph(measured) => {
                let style = &measured.paragraph.style;
                style.space_before + measured.lines_height() + style.space_after
            }
            Self::Table(table) => table.header.height() + table.body.height(),
            Self::Figure(figure) => figure.size.height,
            Self::Spacer(space) => *space,
            Self::PageBreak => 0.0,
        }
    }

    /// The height of the part that has to be on the page the block starts on.
    pub(crate) fn start_height(&self) -> f32 {
        match self {
            Self::Paragraph(measured) => {
                measured.paragraph.style.space_before + measured.start_height()
            }
            Self::Table(table) => {
                let group = table.groups.first();
                table.header.height() + group.map_or(0.0, |rows| table.body.rows_height(rows))
            }
            Self::Figure(_) | Self::Spacer(_) | Self::PageBreak => self.height(),
        }
    }
}

/// Measures blocks.
pub(crate) struct BlockMeasurer<'a> {
    /// The fonts of the document.
    pub(crate) fonts: &'a FontSet,
}

impl BlockMeasurer<'_> {
    /// Measures `blocks`, which are at most `width` wide.
    ///
    /// # Errors
    /// Fails when a block is wider and cannot be divided, or is invalid.
    pub(crate) fn measure_all<'b>(
        &self,
        blocks: &'b [Block],
        width: f32,
    ) -> WriteResult<Vec<MeasuredBlock<'b>>> {
        blocks
            .iter()
            .map(|block| self.measure(block, width))
            .collect()
    }

    /// Measures `block`, which is at most `width` wide.
    fn measure<'b>(&self, block: &'b Block, width: f32) -> WriteResult<MeasuredBlock<'b>> {
        Ok(match block {
            Block::Paragraph(paragraph) => {
                if width <= 0.0 {
                    return Err(WriteError::ContentTooLarge("there is no width for text"));
                }
                MeasuredBlock::Paragraph(MeasuredParagraph {
                    paragraph,
                    lines: LineBreaker::new(self.fonts, width).break_lines(paragraph)?,
                })
            }
            Block::Table(table) => MeasuredBlock::Table(self.measure_table(table, width)?),
            Block::Figure(figure) => {
                if figure.size.width > width + TOLERANCE {
                    return Err(WriteError::ContentTooLarge("a figure is too wide"));
                }
                MeasuredBlock::Figure(figure)
            }
            Block::Spacer(space) => MeasuredBlock::Spacer(space.max(0.0)),
            Block::PageBreak => MeasuredBlock::PageBreak,
        })
    }

    /// The width `block` needs to be broken only where its text has line breaks.
    ///
    /// # Errors
    /// Fails when a font is unknown or cannot be evaluated, or a table is invalid.
    pub(crate) fn natural_width(&self, block: &Block) -> WriteResult<f32> {
        match block {
            Block::Paragraph(paragraph) => {
                LineBreaker::new(self.fonts, f32::INFINITY).natural_width(paragraph)
            }
            Block::Table(table) => {
                let columns = self.natural_columns(table)?;
                Ok(columns.iter().map(|column| column.width).sum())
            }
            Block::Figure(figure) => Ok(figure.size.width),
            Block::Spacer(_) | Block::PageBreak => Ok(0.0),
        }
    }
}
