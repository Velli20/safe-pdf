//! Pages.

use pdf_document::page_geometry::PageGeometry;
use pdf_graphics::{QuarterTurn, Size, rect::Rect};
use pdf_object_reader::object_variant::ObjectVariant;
use pdf_object_writer::{
    DictionaryEncoder, ObjectRef, ObjectStore, ObjectWriteResult, ToPdfEntries, ToPdfObject,
};

use crate::{
    annotation_object::AnnotationObject, drawn_content::DrawnContent, page_tree::PageTree,
};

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
    pub rotation: QuarterTurn,
}

impl PageSetup {
    /// An upright page of `size` points.
    #[must_use]
    pub fn new(size: Size) -> Self {
        Self {
            media_box: Rect::new(size.width, size.height),
            crop_box: None,
            trim_box: None,
            bleed_box: None,
            rotation: QuarterTurn::None,
        }
    }

    /// The bounds and rotation as the attributes of a page.
    pub(crate) fn geometry(&self) -> PageGeometry {
        PageGeometry {
            media_box: Some(self.media_box),
            crop_box: self.crop_box,
            // Written even when upright, since the page would inherit another rotation.
            rotation: Some(self.rotation),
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
    pub(crate) content: DrawnContent,
    /// The annotations on the page, bottom to top.
    pub(crate) annotations: Vec<ObjectRef<AnnotationObject>>,
}

impl ToPdfObject for Page {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let contents = objects.add_stream(self.content.operators.clone())?;

        let setup = &self.setup;
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"Page");
        dictionary.entry(b"Parent", &self.parent)?;
        setup.geometry().describe(&mut dictionary)?;
        dictionary.optional(b"TrimBox", setup.trim_box)?;
        dictionary.optional(b"BleedBox", setup.bleed_box)?;
        dictionary.entry(b"Resources", &self.content.resources)?;
        dictionary.entry(b"Contents", &contents)?;
        if !self.annotations.is_empty() {
            dictionary.entry(b"Annots", self.annotations.as_slice())?;
        }
        Ok(dictionary.finish())
    }
}
