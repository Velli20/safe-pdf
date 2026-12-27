//! Blocks with known dimensions.

use pdf_font_embedding::FontSet;

use crate::{
    error::{WriteError, WriteResult},
    layout_area::TOLERANCE,
    layout_flow::{Block, Figure},
    layout_line::Line,
    layout_line_breaking::LineBreaker,
    layout_list::List,
    layout_paragraph::Paragraph,
    layout_table_measure::MeasuredTable,
    structure_role::StructureRole,
};

/// The least space between a label and its list item, as a multiple of the label's font size.
const LABEL_GAP: f32 = 0.5;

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

/// What a block consists of.
pub(crate) enum MeasuredBlockKind<'a> {
    /// Text.
    Paragraph(MeasuredParagraph<'a>),
    /// A table.
    Table(MeasuredTable<'a>),
    /// An image.
    Figure(&'a Figure),
    /// The height of a list item that only has a label.
    LabelOnly(f32),
    /// Empty vertical space.
    Spacer(f32),
    /// The end of the page.
    PageBreak,
}

impl MeasuredBlockKind<'_> {
    /// Whether a page shows anything of the block, so that a label can be next to it.
    fn is_shown(&self) -> bool {
        match self {
            Self::Paragraph(measured) => !measured.lines.is_empty(),
            Self::Table(_) | Self::Figure(_) | Self::LabelOnly(_) => true,
            Self::Spacer(_) | Self::PageBreak => false,
        }
    }
}

/// The label of a list item with known dimensions.
pub(crate) struct MeasuredLabel {
    /// The text.
    pub(crate) line: Line,
    /// The distance from the left edge of the content.
    pub(crate) left: f32,
    /// The list item, as a position among the containers.
    pub(crate) item: usize,
}

/// A block other than a list, with known dimensions.
pub(crate) struct MeasuredBlock<'a> {
    /// What it consists of.
    pub(crate) kind: MeasuredBlockKind<'a>,
    /// The distance from the left edge of the content.
    pub(crate) left: f32,
    /// What it is in, as a position among the containers.
    pub(crate) container: Option<usize>,
    /// The labels in front of it, from the outermost list.
    pub(crate) labels: Vec<MeasuredLabel>,
}

impl MeasuredBlock<'_> {
    /// The height of the whole block with the space around it.
    pub(crate) fn height(&self) -> f32 {
        match &self.kind {
            MeasuredBlockKind::Paragraph(measured) => {
                let style = &measured.paragraph.style;
                style.space_before + measured.lines_height() + style.space_after
            }
            MeasuredBlockKind::Table(table) => table.header.height() + table.body.height(),
            MeasuredBlockKind::Figure(figure) => figure.size.height,
            MeasuredBlockKind::LabelOnly(height) => *height,
            MeasuredBlockKind::Spacer(space) => *space,
            MeasuredBlockKind::PageBreak => 0.0,
        }
    }

    /// The height of the part that has to be on the page the block starts on.
    pub(crate) fn start_height(&self) -> f32 {
        match &self.kind {
            MeasuredBlockKind::Paragraph(measured) => {
                measured.paragraph.style.space_before + measured.start_height()
            }
            MeasuredBlockKind::Table(table) => {
                let group = table.groups.first();
                table.header.height() + group.map_or(0.0, |rows| table.body.rows_height(rows))
            }
            _ => self.height(),
        }
    }
}

/// A list or a part of one that contains blocks.
pub(crate) struct MeasuredContainer {
    /// What it is in, as a position among the containers.
    pub(crate) parent: Option<usize>,
    /// What it is in the document's structure.
    pub(crate) role: StructureRole,
}

/// Blocks with known dimensions. Those in lists are among the others, so that they are divided
/// between pages in the same way.
#[derive(Default)]
pub(crate) struct MeasuredContent<'a> {
    /// The blocks, in reading order.
    pub(crate) blocks: Vec<MeasuredBlock<'a>>,
    /// What the blocks are in. Each comes after what it is in itself.
    pub(crate) containers: Vec<MeasuredContainer>,
}

impl MeasuredContent<'_> {
    /// The height of all blocks.
    pub(crate) fn height(&self) -> f32 {
        self.blocks.iter().map(MeasuredBlock::height).sum()
    }

    /// Adds a container with the role `role` to `parent`, and returns its position.
    fn add_container(&mut self, parent: Option<usize>, role: StructureRole) -> usize {
        let position = self.containers.len();
        self.containers.push(MeasuredContainer { parent, role });
        position
    }

    /// Puts `label` in front of the first block shown from position `start`. Without one,
    /// the label gets a block of its own.
    fn add_label(&mut self, label: MeasuredLabel, start: usize) {
        let mut blocks = self.blocks.iter_mut().skip(start);
        if let Some(block) = blocks.find(|block| block.kind.is_shown()) {
            block.labels.insert(0, label);
            return;
        }
        self.blocks.push(MeasuredBlock {
            kind: MeasuredBlockKind::LabelOnly(label.line.height),
            left: label.left,
            container: Some(label.item),
            labels: vec![label],
        });
    }
}

/// Where blocks are put.
#[derive(Clone, Copy)]
struct BlockSpace {
    /// The distance from the left edge of the content.
    left: f32,
    /// The width available.
    width: f32,
    /// What the blocks are in, as a position among the containers.
    container: Option<usize>,
}

/// The labels of a list with known dimensions.
struct MeasuredLabels {
    /// The label of each item, if it has one.
    lines: Vec<Option<Line>>,
    /// How far the items are indented.
    indent: f32,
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
    ) -> WriteResult<MeasuredContent<'b>> {
        let mut content = MeasuredContent::default();
        let space = BlockSpace {
            left: 0.0,
            width,
            container: None,
        };
        self.add_blocks(blocks, space, &mut content)?;
        Ok(content)
    }

    /// Measures `blocks` in `space` and adds them to `content`.
    fn add_blocks<'b>(
        &self,
        blocks: &'b [Block],
        space: BlockSpace,
        content: &mut MeasuredContent<'b>,
    ) -> WriteResult<()> {
        for block in blocks {
            let kind = match block {
                Block::Paragraph(paragraph) => {
                    MeasuredBlockKind::Paragraph(self.measure_paragraph(paragraph, space.width)?)
                }
                Block::List(list) => {
                    self.add_list(list, space, content)?;
                    continue;
                }
                Block::Table(table) => {
                    MeasuredBlockKind::Table(self.measure_table(table, space.width)?)
                }
                Block::Figure(figure) => {
                    if figure.size.width > space.width + TOLERANCE {
                        return Err(WriteError::ContentTooLarge("a figure is too wide"));
                    }
                    MeasuredBlockKind::Figure(figure)
                }
                Block::Spacer(height) => MeasuredBlockKind::Spacer(height.max(0.0)),
                Block::PageBreak => MeasuredBlockKind::PageBreak,
            };
            content.blocks.push(MeasuredBlock {
                kind,
                left: space.left,
                container: space.container,
                labels: Vec::new(),
            });
        }
        Ok(())
    }

    /// Divides `paragraph` into lines of `width`.
    fn measure_paragraph<'b>(
        &self,
        paragraph: &'b Paragraph,
        width: f32,
    ) -> WriteResult<MeasuredParagraph<'b>> {
        if width <= 0.0 {
            return Err(WriteError::ContentTooLarge("there is no width for text"));
        }
        Ok(MeasuredParagraph {
            paragraph,
            lines: LineBreaker::new(self.fonts, width).break_lines(paragraph)?,
        })
    }

    /// Measures the items of `list` in `space` and adds them to `content`.
    fn add_list<'b>(
        &self,
        list: &'b List,
        space: BlockSpace,
        content: &mut MeasuredContent<'b>,
    ) -> WriteResult<()> {
        let MeasuredLabels { lines, indent } = self.measure_labels(list)?;
        let role = StructureRole::List(list.numbering);
        let container = content.add_container(space.container, role);
        for (item, line) in list.items.iter().zip(lines) {
            let start = content.blocks.len();
            let position = content.add_container(Some(container), StructureRole::ListItem);
            let body = content.add_container(Some(position), StructureRole::ListBody);
            let body_space = BlockSpace {
                left: space.left + indent,
                width: space.width - indent,
                container: Some(body),
            };
            self.add_blocks(&item.content, body_space, content)?;
            if let Some(line) = line {
                let label = MeasuredLabel {
                    line,
                    left: space.left,
                    item: position,
                };
                content.add_label(label, start);
            }
        }
        Ok(())
    }

    /// Measures the labels of `list`.
    fn measure_labels(&self, list: &List) -> WriteResult<MeasuredLabels> {
        let lines = list
            .labels()
            .map(|label| label.map_or(Ok(None), |label| self.measure_label(label, list)))
            .collect::<WriteResult<Vec<_>>>()?;
        let gap = list.label_style.size * LABEL_GAP;
        let indent = lines
            .iter()
            .flatten()
            .map(|line| line.width + gap)
            .fold(list.indent.max(0.0), f32::max);
        Ok(MeasuredLabels { lines, indent })
    }

    /// Measures `label`, of which only the first line is used.
    fn measure_label(&self, label: String, list: &List) -> WriteResult<Option<Line>> {
        let paragraph = Paragraph::new(label, list.label_style.clone());
        let width = LineBreaker::new(self.fonts, f32::INFINITY).natural_width(&paragraph)?;
        let lines = LineBreaker::new(self.fonts, width).break_lines(&paragraph)?;
        Ok(lines.into_iter().next())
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
            Block::List(list) => {
                let mut widest = 0.0_f32;
                for block in list.items.iter().flat_map(|item| &item.content) {
                    widest = widest.max(self.natural_width(block)?);
                }
                Ok(self.measure_labels(list)?.indent + widest)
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
