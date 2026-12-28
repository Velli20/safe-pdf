use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ObjectHandle, ReadResult, object_id::ObjectId,
};
use std::sync::Arc;

use pdf_annotation_core::{PageAnnotations, SourceAnnotation};
use pdf_graphics::{
    QuarterTurn,
    rect::Rect,
    size::Size,
    viewport::{PageViewport, ViewportError},
};
use pdf_resources::resources::Resources;

use crate::{page_contents::PageContents, page_geometry::PageGeometry};

/// Represents a single page in a PDF document.
///
/// A page object is a dictionary that describes a single page of a document.
/// It contains references to the page's contents (the text, graphics, and images),
/// its resources, and other attributes according to PDF 1.7 specification.
#[derive(Default)]
pub struct PdfPage {
    /// The indirect object holding the page, set by the page tree that lists it; absent when
    /// the tree stores the page directly.
    pub object_id: Option<ObjectId>,
    /// The unparsed contents of the page, which can be a single stream object or
    /// an array of streams. Read the operators with [`crate::document::PdfDocument::content_stream`].
    pub contents: Option<PageContents>,
    /// The raw annotation dictionaries attached to the page.
    pub annotations: Option<Vec<SourceAnnotation>>,
    /// The page's bounds and rotation, including those it inherits.
    pub geometry: PageGeometry,
    /// `/Resources` attribute which defines the resources used by the page.
    pub resources: Option<Arc<Resources>>,
}

impl PdfPage {
    pub const KEY: &'static [u8] = b"Page";

    /// Returns the page's displayed width and height in PDF points.
    ///
    /// Uses the bounds resolved by [`Self::page_bounds`] and swaps the axes for a
    /// sideways `/Rotate` so hosts size their containers with the same geometry
    /// rendering uses.
    pub fn page_size(&self) -> Option<Size> {
        let (bounds, rotation) = self.page_bounds(None)?;
        Some(bounds.size().quarter_turned(rotation))
    }

    /// Fits `bounds_override`, or the page box, into `device_size` with the page `/Rotate`.
    ///
    /// Rejects invalid device dimensions before resolving bounds, then invalid bounds.
    pub fn viewport(
        &self,
        bounds_override: Option<&Rect>,
        device_size: Size,
    ) -> Result<PageViewport, ViewportError> {
        if !device_size.validate() {
            return Err(ViewportError::Dimensions);
        }
        let (bounds, rotation) = self
            .page_bounds(bounds_override)
            .ok_or(ViewportError::Bounds)?;
        PageViewport::new(bounds, rotation, device_size)
    }

    /// Resolves the page box and `/Rotate` shared by rendering and layout.
    ///
    /// The box is chosen in priority order: `bounds_override`, then the page box
    /// resolved by [`PageGeometry::visible_box`], and finally US Letter.
    ///
    /// # Parameters
    ///
    /// - `bounds_override`: Bounds in PDF page coordinates that take precedence over
    ///   the page's own boxes, such as a caller-selected clip region.
    ///
    /// # Returns
    ///
    /// The selected bounds and the page rotation, upright without a `/Rotate`. Returns `None` if `bounds_override`
    /// does not have finite edges and positive dimensions.
    pub fn page_bounds(&self, bounds_override: Option<&Rect>) -> Option<(Rect, QuarterTurn)> {
        let bounds = bounds_override
            .copied()
            .or_else(|| self.geometry.visible_box())
            .unwrap_or(PageGeometry::LETTER);
        if !bounds.is_valid() {
            return None;
        }
        Some((bounds, self.geometry.rotation.unwrap_or_default()))
    }
}

impl FromPdfObject for PdfPage {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let geometry = context.reborrow().decode()?;
        let mut context = context.dictionary()?;
        let contents = context.optional::<PageContents>(b"Contents")?;
        let resources = context
            .optional::<ObjectHandle<Resources>>(b"Resources")?
            .map(|handle| handle.get())
            .transpose()?;
        // `/Annots` that resolves to anything but an array (e.g. a reference whose object
        // number was reused by a later update) holds no annotations.
        let annotations = context
            .lenient::<PageAnnotations>(b"Annots")
            .map(|PageAnnotations(annotations)| annotations);
        Ok(Self {
            object_id: None,
            contents,
            geometry,
            resources,
            annotations,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_size_resolves_malformed_boxes() {
        let page = |media_box: Option<[f32; 4]>, crop_box: Option<[f32; 4]>| PdfPage {
            geometry: PageGeometry {
                media_box: media_box.map(Rect::from),
                crop_box: crop_box.map(Rect::from),
                rotation: None,
            },
            ..PdfPage::default()
        };
        let letter = Some(Size::new(612.0, 792.0));

        let inverted = page(Some([0.0, 792.0, 612.0, 0.0]), None);
        assert_eq!(inverted.page_size(), letter);
        assert_eq!(
            inverted.page_bounds(None),
            Some((Rect::new(612.0, 792.0), QuarterTurn::None))
        );

        let empty = page(Some([0.0; 4]), Some([0.0; 4]));
        assert_eq!(empty.page_size(), letter);

        let disjoint = page(
            Some([0.0, 0.0, 800.0, 600.0]),
            Some([600.0, 800.0, 1000.0, 1000.0]),
        );
        assert_eq!(disjoint.page_size(), Some(Size::new(800.0, 600.0)));

        assert_eq!(page(None, None).page_size(), letter);
    }
}
