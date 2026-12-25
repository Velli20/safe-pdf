//! Arrangement of content over pages.

use pdf_graphics::Size;

use crate::{
    document_builder::DocumentBuilder, error::WriteResult, image::ImageXObject,
    layout_paragraph::Paragraph, layout_table::Table, object_ref::ObjectRef, page::Page,
    page::PageSetup,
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
    /// A table.
    Table(Table),
    /// An image.
    Figure(Figure),
    /// Empty vertical space, in points.
    Spacer(f32),
    /// The end of the page.
    PageBreak,
}

/// Content arranged from top to bottom over as many pages as it needs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Flow {
    /// The content, in reading order.
    pub blocks: Vec<Block>,
}

impl Flow {
    /// Appends a block.
    pub fn push(&mut self, block: Block) {
        self.blocks.push(block);
    }

    /// Draws the content on new pages of `document`, tagging it in reading order.
    ///
    /// # Errors
    /// Fails when a block is wider or taller than a page allows and cannot be divided, or
    /// when drawing does.
    #[expect(unused_variables, reason = "not implemented yet")]
    pub fn draw(
        &self,
        document: &mut DocumentBuilder,
        setup: &PageSetup,
        margins: &Margins,
    ) -> WriteResult<Vec<ObjectRef<Page>>> {
        todo!("measure blocks, divide them between pages and draw each page")
    }
}
