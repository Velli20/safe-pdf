//! Read, render, edit, and extract text from PDF documents in safe Rust.
//!
//! This crate is the front door to Safe-PDF: a small API over the workspace's
//! parsing, interpretation, and rendering crates.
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
//! [`Document::edit`] changes what is on the pages and saves the result:
//!
//! ```no_run
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let mut editor = safe_pdf::Document::open(std::fs::read("file.pdf")?)?.edit();
//! editor.replace_text(0, "Draft", "Final", None)?;
//! let mode = editor.default_save_mode();
//! editor.save(mode, std::fs::File::create("edited.pdf")?)?;
//! # Ok(())
//! # }
//! ```
//!
//! With the `skia` feature, [`Page::rasterize`] draws a page into an RGBA bitmap
//! that encodes to PNG. Any other [`CanvasBackend`] can be driven with
//! [`Page::render`].

mod document;
mod editor;
mod error;
mod page;
#[cfg(feature = "skia")]
mod raster;

pub use document::Document;
pub use editor::{Editor, SaveMode};
pub use error::Error;
pub use page::{Page, PageSize};
pub use pdf_canvas::canvas_backend::CanvasBackend;
pub use pdf_page_content as page_content;
pub use pdf_writer as writer;
#[cfg(feature = "skia")]
pub use raster::Raster;
