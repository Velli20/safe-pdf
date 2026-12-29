//! Browser-backed temporary rendering surfaces.

use crate::{
    budget::Reservation,
    canvas_2d::{CanvasContext, WebCanvas},
    error::{WebCanvasBackendError as Error, WebResult},
};
use pdf_graphics::size::Size;
use wasm_bindgen::JsCast;

/// A temporary Canvas 2D surface that retains its storage-budget reservation.
pub(crate) struct Surface {
    canvas: WebCanvas,
    context: CanvasContext,
    _reservation: Reservation,
}

impl Surface {
    /// Creates a browser surface with the supplied dimensions and budget reservation.
    pub(crate) fn new(size: Size<u32>, reservation: Reservation) -> WebResult<Self> {
        let canvas = temporary_canvas(size)?;
        let context = context(&canvas)?;
        Ok(Self {
            canvas,
            context,
            _reservation: reservation,
        })
    }

    /// Returns the browser canvas holding this surface's pixels.
    pub(crate) fn canvas(&self) -> &WebCanvas {
        &self.canvas
    }

    /// Returns the Canvas 2D context associated with this surface.
    pub(crate) fn context(&self) -> &CanvasContext {
        &self.context
    }

    /// Returns this surface's dimensions in backing pixels.
    pub(crate) fn size(&self) -> Size<u32> {
        Size::new(self.canvas.width(), self.canvas.height())
    }
}

impl Drop for Surface {
    /// Releases this surface's browser backing storage and budget reservation.
    fn drop(&mut self) {
        self.canvas.set_width(0);
        self.canvas.set_height(0);
    }
}

/// Obtains the Canvas 2D context associated with a browser canvas.
pub(crate) fn context(canvas: &WebCanvas) -> WebResult<CanvasContext> {
    canvas.get_context("2d")?.ok_or(Error::ContextUnavailable)
}

/// Creates a canvas that is not shown: an element of the page, or an `OffscreenCanvas` in a
/// worker, which has no page.
fn temporary_canvas(size: Size<u32>) -> WebResult<WebCanvas> {
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return Ok(web_sys::OffscreenCanvas::new(size.width, size.height)?.into());
    };
    let canvas: web_sys::HtmlCanvasElement = document
        .create_element("canvas")?
        .dyn_into()
        .map_err(|_| Error::ContextUnavailable)?;
    canvas.set_width(size.width);
    canvas.set_height(size.height);
    Ok(canvas.into())
}
