//! Creation and editing of PDF documents.
//!
//! **This crate is incomplete.** The types and their relations are in place, but the
//! operations not implemented yet are `todo!()` and panic when called. Steps 1 to 9 of the
//! [order of implementation](#order-of-implementation) are done, which leaves layout:
//! documents of paths, text, images, forms, patterns, gradients and layers can be created and
//! saved, with annotations, form fields, bookmarks, named destinations and attachments.
//! Existing documents can be drawn over, given other pages and metadata, have their
//! annotations and form fields edited, and be saved as an update or a new file. Files can be
//! encrypted, and signed by a [`Signer`] of the host.
//!
//! Content can be tagged with its logical structure, in new and existing documents. New ones
//! can be saved as PDF/A and PDF/UA, which fails with a list of [`ConformanceIssue`]s when they
//! break the standard. PDF/UA needs everything drawn to be tagged or marked as an artifact.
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
//!   it. They differ in the `FileRevision` they write.
//! - Randomness and signing come from the host, through
//!   [`EntropySource`](pdf_encryption::EntropySource) and [`Signer`].
//!
//! # Creating a document
//!
//! ```no_run
//! use pdf_encryption::EntropySource;
//! use pdf_font::FontSource;
//! use pdf_writer::{
//!     Block, ColorSpec, DocumentBuilder, DocumentMetadata, Flow, Margins, PageSetup,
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
//!         let text = canvas.assets().shape(font, 24.0, "Report")?;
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
//!     let mut file = Vec::new();
//!     document.save(&SaveOptions::default(), entropy, &mut file)?;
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
//! use pdf_font::FontSource;
//! use pdf_writer::{DocumentEditor, WriteResult};
//!
//! fn save_annotations(
//!     document: PdfDocument,
//!     annotations: &Snapshot<Unsaved>,
//!     font: FontSource,
//!     entropy: &mut dyn EntropySource,
//! ) -> WriteResult<Vec<u8>> {
//!     let mut editor = DocumentEditor::new(document);
//!     let font = editor.assets().embed_font(font)?;
//!     editor.apply_annotations(annotations, Some(font))?;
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
//! 1. `object_store` and `object_serializer` (done)
//! 2. `file_writer` with cross-references and object streams (done)
//! 3. `operator_encoder`, `resource_builder` and `content_canvas`, with the pages and
//!    resources they draw (done)
//! 4. `image`, then `font` with subsetting by `pdf-font-subset` (done)
//! 5. `document_editor` with incremental updates and rewriting (done)
//! 6. annotations and forms, with bookmarks, named destinations and attachments in new
//!    documents (done)
//! 7. encryption by `pdf-encryption` (done)
//! 8. `structure_tree` and `conformance` (done)
//! 9. `signature` (done)
//! 10. `layout_*`
#![deny(missing_docs)]

mod action;
mod annotation_appearance;
mod annotation_baseline;
mod annotation_builder;
mod annotation_editor;
mod annotation_entries;
mod annotation_object;
mod annotation_style;
mod appearance_box;
mod appearance_frame;
mod appearance_shapes;
mod appearance_text;
mod attachment;
mod button_states;
mod catalog;
mod color;
mod conformance;
mod conformance_check;
mod conformance_color;
mod conformance_content;
mod conformance_fonts;
mod conformance_objects;
mod conformance_structure;
mod content_builder;
mod content_canvas;
mod cross_reference_writer;
mod destination;
mod dictionary_encoder;
mod document_assets;
mod document_builder;
mod document_editor;
mod drawn_content;
mod edited_annotation;
mod edited_annotation_list;
mod edited_catalog;
mod edited_field;
mod edited_form;
mod edited_objects;
mod edited_page_tree;
mod edited_page_tree_loader;
mod edited_structure;
mod entry_changes;
mod error;
mod existing_content;
mod field_object;
mod field_tree;
mod file_body;
mod file_output;
mod file_writer;
mod font;
mod font_descriptor;
mod font_program;
mod font_subset;
mod form_font;
mod form_xobject;
mod glyph_usage;
mod graphics_state;
mod icc_header;
mod image;
mod information_dictionary;
mod interactive_form;
mod layer;
mod layout_flow;
mod layout_line_breaking;
mod layout_paragraph;
mod layout_style;
mod layout_table;
mod linear_function;
mod marked_page;
mod metadata;
mod name_tree;
mod object_copier;
mod object_numbers;
mod object_ref;
mod object_serializer;
mod object_store;
mod object_stream_writer;
mod operator_encoder;
mod outline;
mod output_intent;
mod page;
mod page_editor;
mod page_tree;
mod parent_tree;
mod path_paint;
mod pattern;
mod pdf_date;
mod resource_builder;
mod revision_trailer;
mod save_options;
mod search_tree;
mod shaped_text;
mod signature;
mod signature_editor;
mod signature_field;
mod signature_placeholder;
mod source_page_tree;
mod structure_role;
mod structure_tree;
mod structure_writer;
mod text_operators;
mod to_pdf_object;
mod to_unicode_writer;
mod widget_appearance;
mod xmp_packet;

// Documents.
pub use document_assets::DocumentAssets;
pub use document_builder::DocumentBuilder;
pub use document_editor::DocumentEditor;
pub use error::{WriteError, WriteResult};
pub use metadata::DocumentMetadata;
pub use object_ref::ObjectRef;
pub use object_store::ObjectStore;
pub use page::{Page, PageSetup};
pub use pdf_date::PdfDate;
pub use to_pdf_object::{TextString, ToPdfObject};

// Drawing.
pub use color::ColorSpec;
pub use content_canvas::ContentCanvas;
pub use path_paint::{PathFill, PathPaint, PathStroke};

// Resources.
pub use color::{IccProfile, SpotColor};
pub use form_xobject::FormXObject;
pub use graphics_state::{GraphicsState, SoftMask};
pub use image::ImageXObject;
pub use layer::Layer;
pub use pattern::{Gradient, GradientStop, TilingPattern};

// Text.
pub use font::{EmbeddedFont, FontSet};
pub use shaped_text::{ShapedGlyph, ShapedText};

// Layout.
pub use layout_flow::{Block, Figure, Flow, Margins};
pub use layout_line_breaking::{Line, LineBreaker, LineRun};
pub use layout_paragraph::{Paragraph, TextRun};
pub use layout_style::{ParagraphStyle, TextAlignment, TextStyle};
pub use layout_table::{ColumnWidth, Table, TableCell, TableRow};

// Navigation and attachments.
pub use attachment::{Attachment, AttachmentRelationship};
pub use outline::{Outline, OutlineItem};

// Logical structure.
pub use structure_role::{HeaderScope, ListNumbering, StructureRole};
pub use structure_tree::{StructureElement, StructureElementId, StructureTree};

// Annotations and signatures.
pub use annotation_object::AnnotationObject;
pub use signature::{CertificationLevel, SignatureFormat, SignatureRequest, Signer};

// Saving.
pub use conformance::{Conformance, ConformanceIssue, ConformanceViolation};
pub use output_intent::OutputIntent;
pub use save_options::{FileLayout, PdfVersion, SaveOptions};
