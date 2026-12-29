//! Content that was copied from a page to be pasted on others.

use std::sync::Arc;

use pdf_graphics::{point::Point, transform::Transform};
use pdf_writer::CopiedObjects;
use wasm_bindgen::prelude::*;

use crate::error::WebResult;

/// Content copied with `WebDocument.copy_content`, which any open document can paste. It keeps
/// what it needs of the document it is from in memory until it is freed.
#[wasm_bindgen]
#[derive(Clone)]
pub struct WebCopiedContent {
    /// The objects.
    objects: Arc<CopiedObjects>,
    /// Where the page they are from was displayed.
    page_to_device: Transform,
}

impl WebCopiedContent {
    /// Takes `objects` from a page that `page_to_device` places in device coordinates.
    pub(crate) fn new(objects: CopiedObjects, page_to_device: Transform) -> Self {
        Self {
            objects: Arc::new(objects),
            page_to_device,
        }
    }

    /// The objects.
    pub(crate) fn objects(&self) -> &CopiedObjects {
        &self.objects
    }

    /// Maps the page space the objects are from to that of the page that `page_to_device` places,
    /// so that they are displayed upright and `offset` away from where they were.
    ///
    /// # Errors
    /// Fails when `offset` is not finite or `page_to_device` cannot be inverted.
    pub(crate) fn placement(
        &self,
        offset: Point,
        page_to_device: &Transform,
    ) -> WebResult<Transform> {
        let mut matrix = self.page_to_device;
        matrix
            .concat(&Transform::from_translate(offset.x, offset.y))
            .concat(&page_to_device.try_inverse()?);
        // Fails when it is not finite.
        matrix.try_inverse()?;
        Ok(matrix)
    }
}
