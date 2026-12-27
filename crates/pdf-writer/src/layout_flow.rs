//! Arrangement of content over pages.

use pdf_graphics::{Size, point::Point};
use pdf_image::ImageXObject;
use pdf_object_writer::ObjectRef;

use crate::{
    document_builder::DocumentBuilder,
    document_editor::DocumentEditor,
    error::WriteResult,
    layout_area::ContentArea,
    layout_block::BlockMeasurer,
    layout_drawing::{ContentDrawing, PageCanvas, Tagging},
    layout_link::PageMarks,
    layout_list::List,
    layout_page_bands::{PageBands, PageNumber},
    layout_pagination::Paginator,
    layout_paragraph::Paragraph,
    layout_table::Table,
    layout_target::FlowTarget,
    page::{Page, PageSetup},
    structure_tree::StructureElementId,
};

/// The space between the edges of a page and its content, in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Margins {
    /// Above the content.
    pub top: f32,
    /// Right of the content.
    pub right: f32,
    /// Below the content.
    pub bottom: f32,
    /// Left of the content.
    pub left: f32,
}

impl Margins {
    /// The same margin on every side.
    #[must_use]
    pub const fn uniform(margin: f32) -> Self {
        Self {
            top: margin,
            right: margin,
            bottom: margin,
            left: margin,
        }
    }
}

/// An image placed between other blocks.
#[derive(Debug, Clone, PartialEq)]
pub struct Figure {
    /// The image.
    pub image: ObjectRef<ImageXObject>,
    /// The size it is drawn at, in points.
    pub size: Size,
    /// The description read out instead of the image. PDF/UA requires one.
    pub alternative_text: Option<String>,
}

/// One item of a flow.
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    /// Text.
    Paragraph(Paragraph),
    /// A list.
    List(List),
    /// A table.
    Table(Table),
    /// An image.
    Figure(Figure),
    /// Empty vertical space, in points.
    Spacer(f32),
    /// The end of the page.
    PageBreak,
}

impl Block {
    /// Whether the block is a page break or a list with one.
    pub(crate) fn breaks_page(&self) -> bool {
        match self {
            Self::PageBreak => true,
            Self::List(list) => list
                .items
                .iter()
                .flat_map(|item| &item.content)
                .any(Self::breaks_page),
            _ => false,
        }
    }
}

/// Content arranged from top to bottom over as many pages as it needs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Flow {
    /// The content, in reading order.
    pub blocks: Vec<Block>,
    /// The structure element the content is part of, or `None` to put it at the top level.
    pub parent: Option<StructureElementId>,
}

impl Flow {
    /// Appends a block.
    pub fn push(&mut self, block: Block) {
        self.blocks.push(block);
    }

    /// Draws the content on new pages of `document`, tagging it in reading order. Without
    /// content there are no pages.
    ///
    /// `margins` are those of the page as it is displayed, within its crop box if it has one.
    /// Paragraphs and list items are divided between pages, and so are tables between their rows. A heading
    /// stays on the page of the block after it. Space that does not fit ends the page and does
    /// not continue on the next one.
    ///
    /// # Errors
    /// Fails before drawing anything when a block is wider or taller than a page allows and
    /// cannot be divided, a table is invalid, or a font is not one of the document. Otherwise
    /// fails when drawing does, and the pages finished by then stay in the document.
    pub fn draw(
        &self,
        document: &mut DocumentBuilder,
        setup: &PageSetup,
        margins: &Margins,
    ) -> WriteResult<Vec<ObjectRef<Page>>> {
        self.draw_with_bands(document, setup, margins, |_| PageBands::default())
    }

    /// Draws the content as [`Self::draw`] does, with the header and footer `bands` returns
    /// for each page.
    ///
    /// # Errors
    /// Fails as [`Self::draw`] does. Also fails before drawing anything when a header or
    /// footer does not fit in its margin or contains a page break.
    pub fn draw_with_bands(
        &self,
        document: &mut DocumentBuilder,
        setup: &PageSetup,
        margins: &Margins,
        bands: impl FnMut(PageNumber) -> PageBands,
    ) -> WriteResult<Vec<ObjectRef<Page>>> {
        self.draw_on(FlowTarget::New(document), setup, margins, bands)
    }

    /// Draws the content as [`Self::draw`] does, but on pages inserted before the one of
    /// `editor` at `index`, or at the end when `index` is the page count.
    ///
    /// # Errors
    /// Fails as [`Self::draw`] does, before drawing anything when `index` is past the end, and
    /// when a paragraph names its place like another one in the document. The pages finished by
    /// then stay in the document, including the one with the name.
    pub fn insert(
        &self,
        editor: &mut DocumentEditor,
        index: usize,
        setup: &PageSetup,
        margins: &Margins,
    ) -> WriteResult<Vec<ObjectRef<Page>>> {
        self.insert_with_bands(editor, index, setup, margins, |_| PageBands::default())
    }

    /// Inserts pages as [`Self::insert`] does, with the header and footer `bands` returns for
    /// each. The numbers it is given count only the inserted pages.
    ///
    /// # Errors
    /// Fails as [`Self::insert`] and [`Self::draw_with_bands`] do.
    pub fn insert_with_bands(
        &self,
        editor: &mut DocumentEditor,
        index: usize,
        setup: &PageSetup,
        margins: &Margins,
        bands: impl FnMut(PageNumber) -> PageBands,
    ) -> WriteResult<Vec<ObjectRef<Page>>> {
        let target = FlowTarget::Existing { editor, index };
        self.draw_on(target, setup, margins, bands)
    }

    /// Draws the content on new pages of `target`, with the header and footer `bands` returns
    /// for each.
    fn draw_on(
        &self,
        mut target: FlowTarget<'_>,
        setup: &PageSetup,
        margins: &Margins,
        bands: impl FnMut(PageNumber) -> PageBands,
    ) -> WriteResult<Vec<ObjectRef<Page>>> {
        let area = ContentArea::new(setup, margins)?;
        let measurer = BlockMeasurer {
            fonts: &target.assets().fonts,
        };
        let content = measurer.measure_all(&self.blocks, area.size.width)?;
        let pages = Paginator::new(area.size.height).paginate(&content.blocks)?;
        let count = pages.len();
        let bands: Vec<_> = (1..=count)
            .map(|number| PageNumber { number, count })
            .map(bands)
            .collect();
        let bands = bands
            .iter()
            .map(|bands| measurer.measure_bands(bands, &area))
            .collect::<WriteResult<Vec<_>>>()?;

        let origin = Point::new(area.left, area.top);
        let mut drawing = ContentDrawing::new(&content, Tagging::Below(self.parent));
        pages
            .iter()
            .zip(&bands)
            .map(|(parts, bands)| {
                let mut marks = PageMarks::default();
                let page = target.draw_page(setup.clone(), |canvas| {
                    canvas.transform(&area.matrix);
                    let page = &mut PageCanvas {
                        canvas,
                        marks: &mut marks,
                    };
                    drawing.draw_parts(parts, origin, page)?;
                    bands.draw(&area, page)
                })?;
                marks.add_to(&mut target, page, &area.matrix)?;
                Ok(page)
            })
            .collect()
    }
}
