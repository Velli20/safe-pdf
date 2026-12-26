//! Division of blocks between pages.

use std::{mem, ops::Range};

use crate::{
    error::{WriteError, WriteResult},
    layout_block::{MeasuredBlock, MeasuredBlockKind, MeasuredParagraph},
    layout_flow::Figure,
    layout_line::Line,
    layout_line_breaking::TOLERANCE,
    layout_paragraph::Paragraph,
    layout_table_measure::MeasuredTable,
};

/// What a page shows of a block.
pub(crate) enum BlockPart<'a> {
    /// Lines of a paragraph.
    Lines {
        /// The paragraph.
        paragraph: &'a Paragraph,
        /// The lines.
        lines: &'a [Line],
    },
    /// Rows of a table, below its header.
    Rows {
        /// The table.
        table: &'a MeasuredTable<'a>,
        /// The rows of the body.
        rows: Range<usize>,
        /// Whether the header was shown on a page before.
        repeats_header: bool,
    },
    /// An image.
    Figure(&'a Figure),
    /// Nothing but the label of a list item.
    LabelOnly,
}

/// A part of a block with its place on the page.
pub(crate) struct PlacedPart<'a> {
    /// The position of the block in the flow.
    pub(crate) block: usize,
    /// The distance from the top of the content area.
    pub(crate) top: f32,
    /// The part.
    pub(crate) part: BlockPart<'a>,
}

/// Divides blocks between pages.
pub(crate) struct Paginator<'a> {
    /// The height of the content area.
    height: f32,
    /// The finished pages.
    pages: Vec<Vec<PlacedPart<'a>>>,
    /// The parts on the current page.
    parts: Vec<PlacedPart<'a>>,
    /// The height used on the current page.
    used: f32,
    /// The position of the current block.
    block: usize,
}

impl<'a> Paginator<'a> {
    /// Creates a paginator for pages with `height` points for content.
    pub(crate) fn new(height: f32) -> Self {
        Self {
            height,
            pages: Vec::new(),
            parts: Vec::new(),
            used: 0.0,
            block: 0,
        }
    }

    /// Divides `blocks` between pages.
    ///
    /// # Errors
    /// Fails when something that cannot be divided does not fit on an empty page.
    pub(crate) fn paginate(
        mut self,
        blocks: &'a [MeasuredBlock<'a>],
    ) -> WriteResult<Vec<Vec<PlacedPart<'a>>>> {
        for (index, block) in blocks.iter().enumerate() {
            self.block = index;
            match &block.kind {
                MeasuredBlockKind::Paragraph(paragraph) => {
                    let following = blocks.get(index..).unwrap_or_default();
                    if paragraph.is_heading() && self.strands_heading(following) {
                        self.end_page();
                    }
                    self.place_paragraph(paragraph)?;
                }
                MeasuredBlockKind::Table(table) => self.place_table(table)?,
                MeasuredBlockKind::Figure(figure) => {
                    let part = BlockPart::Figure(figure);
                    self.place_whole(part, figure.size.height, "a figure is too high")?;
                }
                MeasuredBlockKind::LabelOnly(height) => {
                    self.place_whole(BlockPart::LabelOnly, *height, "a list label is too high")?;
                }
                MeasuredBlockKind::Spacer(space) if self.fits(*space) => self.used += space,
                MeasuredBlockKind::Spacer(_) | MeasuredBlockKind::PageBreak => self.end_page(),
            }
        }
        if !self.is_at_top() {
            self.end_page();
        }
        Ok(self.pages)
    }

    /// Whether nothing is on the current page.
    fn is_at_top(&self) -> bool {
        self.parts.is_empty() && self.used <= 0.0
    }

    /// Whether `height` more fits on the current page.
    fn fits(&self, height: f32) -> bool {
        self.used + height <= self.height + TOLERANCE
    }

    /// Finishes the current page.
    fn end_page(&mut self) {
        self.pages.push(mem::take(&mut self.parts));
        self.used = 0.0;
    }

    /// Finishes the current page to make space for `content`.
    ///
    /// # Errors
    /// Fails when the page is empty, so that the next one has no more space.
    fn make_space(&mut self, content: &'static str) -> WriteResult<()> {
        if self.is_at_top() {
            return Err(WriteError::ContentTooLarge(content));
        }
        self.end_page();
        Ok(())
    }

    /// Adds `part`, which is `height` high, below the others.
    fn place(&mut self, part: BlockPart<'a>, height: f32) {
        self.parts.push(PlacedPart {
            block: self.block,
            top: self.used,
            part,
        });
        self.used += height;
    }

    /// Whether the heading that `blocks` start with would be separated from the block after
    /// it, but not on the next page.
    fn strands_heading(&self, blocks: &[MeasuredBlock<'_>]) -> bool {
        let mut height = 0.0;
        for block in blocks {
            let introduces = match &block.kind {
                MeasuredBlockKind::Paragraph(paragraph) => paragraph.is_heading(),
                MeasuredBlockKind::Spacer(_) => true,
                _ => false,
            };
            if !introduces {
                height += block.start_height();
                break;
            }
            height += block.height();
        }
        !self.is_at_top() && !self.fits(height) && height <= self.height
    }

    /// Places the lines of `measured`.
    fn place_paragraph(&mut self, measured: &'a MeasuredParagraph<'a>) -> WriteResult<()> {
        let MeasuredParagraph { paragraph, lines } = measured;
        let mut rest = lines.as_slice();
        let mut space_before = paragraph.style.space_before;
        loop {
            if self.is_at_top() {
                space_before = 0.0;
            }
            let count = self.line_count(rest, space_before, measured.min_lines());
            let (placed, others) = rest.split_at_checked(count).unwrap_or((rest, &[]));
            if !placed.is_empty() || rest.is_empty() {
                self.used += space_before;
                let part = BlockPart::Lines {
                    paragraph,
                    lines: placed,
                };
                self.place(part, placed.iter().map(|line| line.height).sum());
            }
            if others.is_empty() {
                self.used += paragraph.style.space_after;
                return Ok(());
            }
            self.make_space("a line is too high")?;
            rest = others;
        }
    }

    /// How many of `lines` to put on the current page, below `space_before`. At least
    /// `min_lines` stay together, unless an empty page has no space for them.
    fn line_count(&self, lines: &[Line], space_before: f32, min_lines: usize) -> usize {
        let mut height = space_before;
        let fitting = lines
            .iter()
            .take_while(|line| {
                height += line.height;
                self.fits(height)
            })
            .count();
        if fitting == lines.len() {
            return fitting;
        }
        let count = fitting.min(lines.len().saturating_sub(min_lines));
        if count >= min_lines {
            return count;
        }
        if self.is_at_top() { fitting } else { 0 }
    }

    /// Places `part`, which is `height` high and cannot be divided. `problem` describes it
    /// being too high for a page.
    fn place_whole(
        &mut self,
        part: BlockPart<'a>,
        height: f32,
        problem: &'static str,
    ) -> WriteResult<()> {
        while !self.fits(height) {
            self.make_space(problem)?;
        }
        self.place(part, height);
        Ok(())
    }

    /// Places the rows of `table`, with its header on each page.
    fn place_table(&mut self, table: &'a MeasuredTable<'a>) -> WriteResult<()> {
        let header_height = table.header.height();
        let mut groups = table.groups.iter().peekable();
        let mut start = 0;
        let mut repeats_header = false;
        loop {
            let mut end = start;
            let mut height = header_height;
            while let Some(group) =
                groups.next_if(|group| self.fits(height + table.body.rows_height(group)))
            {
                height += table.body.rows_height(group);
                end = group.end;
            }
            let is_finished = groups.peek().is_none();
            if end > start || (is_finished && self.fits(height)) {
                let part = BlockPart::Rows {
                    table,
                    rows: start..end,
                    repeats_header,
                };
                self.place(part, height);
                repeats_header = true;
                start = end;
                if is_finished {
                    return Ok(());
                }
            }
            self.make_space("a table row is too high")?;
        }
    }
}
