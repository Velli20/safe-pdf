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
//! editor.replace_text(0, &safe_pdf::TextQuery::exact("Draft"), "Final", None)?;
//! let mode = editor.default_save_mode();
//! editor.save(mode, std::fs::File::create("edited.pdf")?)?;
//! # Ok(())
//! # }
//! ```
//!
//! [`Editor::edit_page`] also adds content to a page:
//!
//! ```no_run
//! use safe_pdf::{graphics::rect::Rect, writer::{ColorSpec, ImageFit, NewText, ParagraphStyle}};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let mut editor = safe_pdf::Document::open(std::fs::read("file.pdf")?)?.edit();
//! let font = editor.embed_font(std::fs::read("font.ttf")?)?;
//! let logo = editor.add_image(std::fs::read("logo.png")?)?;
//! editor.edit_page(0, |page| {
//!     page.add_image(logo, &Rect::from([72.0, 72.0, 172.0, 122.0]), ImageFit::Contain)?;
//!     page.add_text(&Rect::from([72.0, 600.0, 300.0, 700.0]), &NewText {
//!         text: "Approved".to_owned(),
//!         fonts: vec![font],
//!         size: 14.0,
//!         color: ColorSpec::Gray(0.0),
//!         style: ParagraphStyle::default(),
//!     })
//! })?;
//! # Ok(())
//! # }
//! ```
//!
//! [`Editor::fill_form`] fills values into a form, which can come from FDF and XFDF files:
//!
//! ```no_run
//! use safe_pdf::{Document, FormData, FormDataFormat};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let mut editor = Document::open(std::fs::read("form.pdf")?)?.edit();
//! let blank = editor.form_data()?.write(FormDataFormat::Xfdf)?;
//! std::fs::write("blank.xfdf", blank)?;
//! let report = editor.fill_form(&FormData::read(&std::fs::read("filled.xfdf")?)?, None)?;
//! for rejected in report.rejected {
//!     println!("{}: {}", rejected.name, rejected.reason);
//! }
//! # Ok(())
//! # }
//! ```
//!
//! [`ImageDocument`] creates a document from images:
//!
//! ```no_run
//! use safe_pdf::{ImageDocument, writer::ImagePage};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let mut document = ImageDocument::default();
//! document.add_page(std::fs::read("scan.jpg")?, &ImagePage::Resolution(300.0))?;
//! document.save(std::fs::File::create("scan.pdf")?)?;
//! # Ok(())
//! # }
//! ```
//!
//! [`Editor::add_recognized_text`] makes a scanned page searchable with the words that an OCR engine
//! found. [`Page::scan`] tells which pages need it. With the `skia` feature,
//! `Page::rasterize_for_recognition` draws the image for the engine.
//!
//! [`Document::compare`] finds what differs between the text of two documents.
//! [`Document::blocks`] reads headings, paragraphs, lists, tables and images, to export them to
//! Markdown or Word.
//!
//! With the `skia` feature, [`Page::rasterize`] draws a page into an RGBA bitmap
//! that encodes to PNG. Any other [`CanvasBackend`] can be driven with
//! [`Page::render`].

mod document;
mod document_comparison;
mod document_export;
mod editor;
mod editor_forms;
mod editor_stamps;
mod error;
mod image_document;
mod page;
#[cfg(feature = "skia")]
mod page_comparison;
#[cfg(feature = "skia")]
mod raster;

pub use document::Document;
pub use document_comparison::DocumentComparison;
pub use editor::{Editor, SaveMode};
pub use error::Error;
pub use image_document::ImageDocument;
pub use page::{Page, PageSize};
#[cfg(feature = "skia")]
pub use page_comparison::{DifferingArea, PageDifference};
pub use pdf_annotation_core as annotation;
pub use pdf_canvas::canvas_backend::CanvasBackend;
pub use pdf_compare as compare;
pub use pdf_document::{
    destination_view::{DestinationPoint, DestinationView},
    document_destinations::ResolvedDestination,
    document_outline::{Bookmark, BookmarkStyle, BookmarkTarget, DocumentOutline},
};
pub use pdf_export as export;
pub use pdf_form_data::{
    FormData, FormDataError, FormDataField, FormDataFormat, FormDataValue, FormFillReport,
    RejectedValue, RejectionReason,
};
pub use pdf_graphics as graphics;
pub use pdf_page_content as page_content;
pub use pdf_page_content::{
    FontSubstitution, PageReading, PageScan, SubstitutedFonts, TextMatch, TextQuery,
};
#[cfg(feature = "skia")]
pub use pdf_scan::Skew;
pub use pdf_structure as structure;
pub use pdf_structure::DocumentStructure;
pub use pdf_text_engine::MissingCharacters;
pub use pdf_writer as writer;
#[cfg(feature = "skia")]
pub use raster::Raster;
