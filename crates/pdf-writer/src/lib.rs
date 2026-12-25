//! Creation and editing of PDF documents.
//!
//! **This crate is an architectural skeleton.** The types and their relations are in place,
//! but most operations are `todo!()` and panic when called. Steps 1 to 4 of the
//! [order of implementation](#order-of-implementation) are done, except tagging and signing:
//! documents of paths, text, images, forms, patterns, gradients and layers can be created and
//! saved.
//!
//! # Structure
//!
//! ```text
//! layout_* -> ContentCanvas -> PdfOperatorVariant -> content streams -+
//! fonts, images, annotations, tags ---- ToPdfObject ------------------+-> ObjectStore
//! DocumentBuilder | DocumentEditor -----------------------------------+
//! ObjectStore -> FileWriter (object streams, cross-references, encryption, signature)
//! ```
//!
//! - Objects are the reader's own [`ObjectVariant`](pdf_object_reader::object_variant::ObjectVariant).
//!   [`ToPdfObject`] converts values into them, as `FromPdfObject` converts them back.
//! - [`ObjectRef`] is a typed reference. Reserving an object before filling it lets objects
//!   refer to each other.
//! - [`DocumentBuilder`] and [`DocumentEditor`] share [`DocumentAssets`] and everything below
//!   it. They differ in the [`FileRevision`](file_writer::FileRevision) they write.
//! - Randomness and signing come from the host, through
//!   [`EntropySource`](pdf_encryption::EntropySource) and [`Signer`].
//!
//! # Creating a document
//!
//! ```no_run
//! use pdf_encryption::EntropySource;
//! use pdf_font::FontSource;
//! use pdf_writer::{
//!     Block, ColorSpec, Conformance, DocumentBuilder, DocumentMetadata, Flow, Margins, PageSetup,
//!     Paragraph, SaveOptions, StructureElement, StructureRole, TextStyle, WriteResult,
//! };
//! use pdf_graphics::{Size, point::Point};
//!
//! fn create(font: FontSource, entropy: &mut dyn EntropySource) -> WriteResult<Vec<u8>> {
//!     let mut document = DocumentBuilder::new(DocumentMetadata {
//!         title: Some("Report".to_owned()),
//!         language: Some("en-US".to_owned()),
//!         ..DocumentMetadata::default()
//!     });
//!     let font = document.embed_font(font)?;
//!
//!     // Placed by hand.
//!     document.draw_page(PageSetup::new(Size::A4), |canvas| {
//!         let heading = StructureElement::new(StructureRole::Heading(1));
//!         let heading = canvas.assets().structure.add(None, heading);
//!         let text = canvas.assets().fonts.shape(font, 24.0, "Report")?;
//!         canvas.tagged(heading, |canvas| {
//!             canvas.draw_text(&text, Point::new(72.0, 720.0), &ColorSpec::Gray(0.0))
//!         })
//!     })?;
//!
//!     // Laid out over as many pages as needed.
//!     let body = TextStyle { font, size: 11.0, color: ColorSpec::Gray(0.0) };
//!     let mut flow = Flow::default();
//!     flow.push(Block::Paragraph(Paragraph::new("Findings.", body)));
//!     flow.draw(&mut document, &PageSetup::new(Size::A4), &Margins::uniform(72.0))?;
//!
//!     let options = SaveOptions {
//!         conformance: vec![Conformance::PdfUa2],
//!         ..SaveOptions::default()
//!     };
//!     let mut file = Vec::new();
//!     document.save(&options, entropy, &mut file)?;
//!     Ok(file)
//! }
//! ```
//!
//! # Editing a document
//!
//! ```no_run
//! use pdf_annotation_core::engine::{Snapshot, Unsaved};
//! use pdf_document::document::PdfDocument;
//! use pdf_encryption::EntropySource;
//! use pdf_writer::{DocumentEditor, WriteResult};
//!
//! fn save_annotations(
//!     document: PdfDocument,
//!     annotations: &Snapshot<Unsaved>,
//!     entropy: &mut dyn EntropySource,
//! ) -> WriteResult<Vec<u8>> {
//!     let mut editor = DocumentEditor::new(document);
//!     editor.apply_annotations(annotations)?;
//!     let mut file = Vec::new();
//!     editor.save_incremental(entropy, &mut file)?;
//!     Ok(file)
//! }
//! ```
//!
//! # Order of implementation
//!
//! Each step can be checked by reading its output back with `pdf-document`:
//!
//! 1. [`object_store`] and [`object_serializer`] (done)
//! 2. [`file_writer`] with cross-references and object streams (done, except signing)
//! 3. [`operator_encoding`], [`resource_builder`] and [`content_canvas`], with the pages and
//!    resources they draw (done, except tagging)
//! 4. [`image`], then [`font`] with subsetting (done)
//! 5. [`document_editor`] with incremental updates
//! 6. annotations and forms
//! 7. encryption
//! 8. [`structure_tree`] and [`conformance`]
//! 9. [`signature`]
//! 10. `layout_*`
#![deny(missing_docs)]
#![expect(
    dead_code,
    unused_variables,
    reason = "stubs do not use their inputs yet; remove once they are implemented"
)]

pub mod action;
pub mod annotation_appearance;
pub mod annotation_encoding;
pub mod attachment;
pub mod catalog;
mod cff_dict;
mod cff_writer;
mod charstring_calls;
pub mod color;
pub mod conformance;
pub mod content_builder;
pub mod content_canvas;
pub mod cross_reference_writer;
pub mod destination;
mod dictionary_encoder;
pub mod document_assets;
pub mod document_builder;
pub mod document_editor;
pub mod drawn_content;
pub mod encode;
pub mod error;
mod file_body;
pub mod file_writer;
pub mod font;
mod font_descriptor;
pub mod font_program;
pub mod font_subset;
mod font_subset_cff;
mod font_subset_glyf;
pub mod form_field_encoding;
pub mod form_xobject;
pub mod glyph_usage;
pub mod graphics_state;
pub mod image;
pub mod interactive_form;
pub mod layer;
pub mod layout_flow;
pub mod layout_line_breaking;
pub mod layout_paragraph;
pub mod layout_style;
pub mod layout_table;
mod linear_function;
pub mod metadata;
pub mod name_tree;
mod object_numbers;
pub mod object_ref;
pub mod object_serializer;
pub mod object_store;
pub mod object_stream_writer;
pub mod operator_encoding;
pub mod outline;
pub mod output_intent;
pub mod page;
pub mod page_tree;
pub mod path_paint;
pub mod pattern;
pub mod resource_builder;
pub mod save_options;
pub mod shaped_text;
pub mod signature;
pub mod signature_placeholder;
pub mod structure_role;
pub mod structure_tree;
mod text_operators;
mod to_unicode_writer;

pub use color::ColorSpec;
pub use conformance::{Conformance, ConformanceIssue};
pub use content_canvas::ContentCanvas;
pub use document_assets::DocumentAssets;
pub use document_builder::DocumentBuilder;
pub use document_editor::DocumentEditor;
pub use encode::ToPdfObject;
pub use error::{WriteError, WriteResult};
pub use layout_flow::{Block, Flow, Margins};
pub use layout_paragraph::Paragraph;
pub use layout_style::{ParagraphStyle, TextAlignment, TextStyle};
pub use layout_table::Table;
pub use metadata::DocumentMetadata;
pub use object_ref::ObjectRef;
pub use object_store::ObjectStore;
pub use page::PageSetup;
pub use save_options::{FileLayout, PdfVersion, SaveOptions};
pub use signature::{SignatureRequest, Signer};
pub use structure_role::StructureRole;
pub use structure_tree::StructureElement;
