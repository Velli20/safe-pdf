//! Read, write, render, and extract text from PDF documents in safe Rust.
//!
//! This crate is the front door to Safe-PDF: a small API over the workspace's
//! parsing, writing, interpretation, and rendering crates.
//!
//! ```no_run
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let document = safe_pdf::Document::open(std::fs::read("file.pdf")?)?;
//! for page in document.pages() {
//!     let page = page?;
//!     let size = page.size();
//!     println!("{} x {} pt", size.width, size.height);
//!     println!("{}", page.text()?);
//! }
//! # Ok(())
//! # }
//! ```
//!
//! With the `skia` feature, [`Page::rasterize`] draws a page into an RGBA bitmap
//! that encodes to PNG. Any other [`CanvasBackend`] can be driven with
//! [`Page::render`].

mod document;
mod error;
mod page;
#[cfg(feature = "skia")]
mod raster;

pub use document::Document;
pub use error::Error;
pub use page::Page;
pub use pdf_canvas::canvas_backend::CanvasBackend;
pub use pdf_font::Standard14Font;
pub use pdf_writer::{
    ContentBuilder, DocumentBuilder, DocumentInfo, FontId, ImageId, JpegColorSpace, ObjectCopier,
    PageBuilder, PageSize, PdfWriter, WriteError, WriterOptions, XrefMode, copy_page,
    extract_pages, merge_documents,
};
#[cfg(feature = "skia")]
pub use raster::Raster;
