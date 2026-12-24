//! Pages.

use pdf_graphics::{Size, rect::Rect};
use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    annotation_encoding::AnnotationObject, content_builder::ContentBuilder, encode::ToPdfObject,
    error::WriteResult, object_ref::ObjectRef, object_store::ObjectStore, page_tree::PageTree,
    resource_builder::ResourceBuilder,
};

/// The clockwise rotation a page is displayed with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PageRotation {
    /// Upright.
    #[default]
    None,
    /// A quarter turn.
    Clockwise90,
    /// Upside down.
    Half,
    /// Three quarter turns.
    Clockwise270,
}

/// The dimensions of a page, in points.
#[derive(Debug, Clone, PartialEq)]
pub struct PageSetup {
    /// The bounds of the medium.
    pub media_box: Rect,
    /// The part shown and printed, when it is smaller than the medium.
    pub crop_box: Option<Rect>,
    /// The part kept after trimming, which PDF/X and print workflows use.
    pub trim_box: Option<Rect>,
    /// The part printed beyond the trim to allow for cutting inaccuracy.
    pub bleed_box: Option<Rect>,
    /// The displayed rotation.
    pub rotation: PageRotation,
}

impl PageSetup {
    /// ISO A4.
    pub const A4: Size = Size::new(595.276, 841.89);
    /// US Letter.
    pub const LETTER: Size = Size::new(612.0, 792.0);

    /// An upright page of `size` points.
    #[must_use]
    pub fn new(size: Size) -> Self {
        Self {
            media_box: Rect::new(size.width, size.height),
            crop_box: None,
            trim_box: None,
            bleed_box: None,
            rotation: PageRotation::None,
        }
    }
}

/// A drawn page.
#[derive(Debug)]
pub struct Page {
    /// The page's dimensions.
    pub(crate) setup: PageSetup,
    /// The page-tree node listing the page.
    pub(crate) parent: ObjectRef<PageTree>,
    /// What the page draws.
    pub(crate) content: ContentBuilder,
    /// What the content uses.
    pub(crate) resources: ResourceBuilder,
    /// The annotations on the page, bottom to top.
    pub(crate) annotations: Vec<ObjectRef<AnnotationObject>>,
}

impl ToPdfObject for Page {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write the page dictionary and its content stream")
    }
}
