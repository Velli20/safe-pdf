//! Errors returned by the facade.

use pdf_annotation_core::AnnotationLayerError;
use pdf_document::error::PdfReaderError;
use pdf_font::FontError;
use pdf_renderer::PdfRendererError;
use pdf_writer::WriteError;
use thiserror::Error;

/// An error from opening, inspecting, or rendering a document.
#[derive(Debug, Error)]
pub enum Error {
    /// The bytes could not be read as a PDF document, or the password was wrong.
    #[error("cannot read document: {0}")]
    Read(#[from] PdfReaderError),
    /// The page content could not be interpreted or drawn.
    #[error("cannot render page: {0}")]
    Render(#[from] PdfRendererError),
    /// The font file cannot be used.
    #[error("cannot use font: {0}")]
    Font(#[from] FontError),
    /// The document could not be changed or saved.
    #[error("cannot edit document: {0}")]
    Edit(#[from] WriteError),
    /// The annotations or form fields could not be read or changed.
    #[error("cannot edit annotations: {0}")]
    Annotations(#[from] AnnotationLayerError),
    /// The requested page index is past the end of the document.
    #[error("page index {index} is out of range; the document has {count} pages")]
    PageOutOfRange {
        /// The zero-based index that was requested.
        index: usize,
        /// The number of pages in the document.
        count: usize,
    },
    /// The page has no usable media box, so it has no size to render at.
    #[error("page index {index} has no valid page box")]
    MissingPageBox {
        /// The zero-based index of the page.
        index: usize,
    },
    /// The scaled page does not fit a raster surface.
    #[cfg(feature = "skia")]
    #[error("a {width} x {height} raster is out of range")]
    RasterSize {
        /// The requested width in pixels.
        width: f32,
        /// The requested height in pixels.
        height: f32,
    },
    /// The raster surface could not be allocated.
    #[cfg(feature = "skia")]
    #[error("cannot allocate a raster surface")]
    SurfaceAllocation,
    /// The rendered pixels could not be read back.
    #[cfg(feature = "skia")]
    #[error("cannot read raster pixels")]
    PixelReadback,
    /// The rendered pixels could not be encoded as PNG.
    #[cfg(feature = "skia")]
    #[error("cannot encode raster as PNG")]
    PngEncoding,
}
