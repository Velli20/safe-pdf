//! Creation and editing of PDF documents.
//!
//! Documents of paths, text, images, forms, patterns, gradients and layers can be created and
//! saved, with annotations, form fields, bookmarks, named destinations and attachments.
//! Content is placed by hand, or a [`Flow`] of paragraphs, lists, tables and images is laid out
//! over as many pages as it needs, with links, page headers and footers.
//! Existing documents can be drawn over, have what their pages draw changed, be given other
//! pages, also from other documents, and metadata, have their annotations and form fields edited, and be saved as an update
//! or a new file. A flow can be laid out on pages inserted between theirs. Files can be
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
//!
//! existing content -> PageContent -> PageContentEditor -> ContentRewriter -> content stream
//! ```
//!
//! - Values become objects through [`ToPdfObject`] and are collected in the [`ObjectStore`] of
//!   `pdf-object-writer`, where [`ObjectRef`] is a typed reference to one. Types of other crates
//!   are encoded by the crate that owns them.
//! - Tagged content is collected in the [`StructureTree`] of `pdf-structure`. `pdf-standards`
//!   checks the finished objects before they are written.
//! - [`DocumentBuilder`] and [`DocumentEditor`] share [`DocumentAssets`] and everything below
//!   it. They differ in the `FileRevision` they write.
//! - Randomness and signing come from the host, through
//!   [`EntropySource`](pdf_encryption::EntropySource) and [`Signer`]. A host that cannot sign
//!   right away takes a [`PreparedSignature`] and completes it later. Signatures of existing
//!   documents are validated by `pdf-signature`, which also tells here which of them
//!   changes would break.
//! - [`Flow`] measures its blocks, then divides them between pages, and only then draws. Links
//!   and named places are added to each page once it is drawn. `FlowTarget` hides whether the
//!   pages go into a new or an existing document.
//!   [`LineBreaker`] can also be used on its own.
//! - [`PageContentEditor`] collects changes to the objects of a
//!   [`PageContent`](pdf_page_content::PageContent), which are then applied together. The
//!   operators of other objects are kept, but all are written anew: comments and operators that
//!   are not understood are lost. It also draws new content above the existing one, such as
//!   [`NewText`] and images that are upright as the page is displayed.
//! - [`DocumentEditor::revised_page`] reads a changed page back for drawing it, without writing a
//!   file. [`EditHistory`] makes [`DocumentChange`]s and edits of annotations and fields that can
//!   be undone in one order.
//!
//! # Limits of editing content
//!
//! [`PageContentEditor::replace_text`] does not lay text out again: what the same operator shows
//! after replaced text moves along, and everything else stays.
//! [`PageContentEditor::replace_in_paragraph`] breaks the lines of the paragraph again, but moves
//! nothing else, so a paragraph with more lines can cover what is below it.
//! [`PageContentEditor::change_paragraph`] also changes the look of parts of a paragraph, its
//! alignment and line spacing. [`PageContentEditor::replace_text_reflowed`] and
//! [`PageContentEditor::restyle_text_reflowed`] change many places at once, and tell which of them
//! could not be changed. Lines and areas drawn around text, such as underlines and links, do not
//! follow it.
//!
//! Text that runs from right to left or top to bottom is only replaced as part of a paragraph.
//! Patterns and soft masks do not move with an object, and an object that shares a clip
//! with others stays clipped by it. Replacing the recognized text of a scanned page does not
//! change the scan.
//!
//! A form XObject is one object of the page. [`DocumentEditor::edit_form_content`] changes what it
//! draws, in one place or wherever it is used. It still only shows what is within its bounds.
//!
//! An object that is drawn in another place of the drawing order gets a copy of the clips and
//! soft masks it shared with others, and moves along with them from then on. One that is tagged
//! together with others can only be reordered with them, copies are not tagged, and what text
//! clips cannot be copied or reordered.
//!
//! None of this is redaction. A cropped image keeps the pixels that are hidden. An incremental
//! update keeps the original content in the file, and even in a rewritten one the removed text
//! can remain in metadata, attachments, structure elements, annotations and other pages. Only
//! [`DocumentEditor::save_redacted`] removes content for good. Changes also break existing
//! signatures, or are shown as made after signing.
//!
//! # Scanned pages
//!
//! [`DocumentEditor::add_recognized_text`] adds the words that an OCR engine found on the image of a
//! page as invisible text, for searching, selecting and copying. It uses a small font without
//! outlines, in which every character of every script has a code, so no font for the script is
//! needed. [`PageScan`](pdf_page_content::PageScan) tells which pages need that, and
//! [`DocumentEditor::straighten_page`] turns a page whose paper was not straight.
//!
//! Recognizing text again does not replace what was added before, and the text is not tagged.
//!
//! # Redaction
//!
//! [`DocumentEditor::save_redacted`] writes a new file without the areas and texts of a
//! [`Redaction`]. It has no earlier revisions and no objects that nothing refers to. The written
//! bytes are read again like any other file, every object is decoded and searched, and nothing is
//! output when something is left. [`WriteError::Redaction`] then has each [`RedactionProblem`].
//!
//! ## What is removed
//!
//! - From areas: glyphs that are covered even in part, the covered parts of paths and clips, the
//!   covered pixels of images and their masks, which become zero, and annotations and fields that
//!   reach into them. This includes forms, soft masks, and text that is clipped or invisible.
//!   Images are stored without loss afterwards, those in JPEG 2000 with other colors. An inline
//!   image is removed as a whole.
//! - Texts, wherever the document has them: in what pages, forms, patterns, soft masks and
//!   annotations draw, also where a line ends in between, and in tags, marked content, bookmarks,
//!   metadata, fields, actions and other strings. Metadata streams and rich text are removed as a
//!   whole. Where the text is drawn together with an image, as in the recognized text of a scan,
//!   the pixels there are overwritten too.
//! - Alternative texts of tagged content from which something is removed, thumbnails, alternate
//!   images, private data of applications and XFA forms.
//!
//! Saving fails when something in an area is painted with a tiling pattern, a mesh or a function
//! that cannot be cut, when an image cannot be decoded, when glyphs are composed of other text, and
//! when a text remains in a place it cannot be removed from, such as a script or the data of an
//! image. It also fails until [`Redaction`] decides about text of areas that is repeated
//! elsewhere, content that is also drawn where no area covers it, attached files, text with
//! unknown characters, names with one of the texts, and the loss of encryption.
//!
//! ## What the widths of removed text tell
//!
//! A row from which text is removed is set anew: glyphs follow each other at the advance of the
//! font, without kerning and justification, a space is as wide as in the font, and other gaps
//! between words are a quarter of the font size. A removed text becomes a gap of three times the
//! font size, however long it was. After an area, text continues at a fixed distance from the
//! area. Underlines, backgrounds, links and markup of the row are removed.
//!
//! So names of any length leave the same row. What can still be seen is:
//!
//! - where the row starts, which depends on its length when it is centered or set to the right,
//!   and where lines are broken;
//! - where text continues after a gap of more than twice the font size, such as in another column,
//!   and rows that another content stream continues;
//! - the size of the boxes on images, which is that of the text, and the size of areas, which is
//!   up to the caller;
//! - which glyphs, widths and characters embedded fonts have. A subset for a single word tells its
//!   letters.
//!
//! ## What is not found
//!
//! - Text that images show, or that is drawn as paths. [`RedactionReport`] counts the images. Areas
//!   have to be used for them.
//! - Text that is encoded in ways the file does not tell: with escapes of a script, with decomposed
//!   characters, or in the data of a format that is not known. Texts of fewer than four bytes, or
//!   six in binary data, are not searched for in raw data, where they occur by chance.
//! - Copies of the text of an area that other pages show, and those shorter than four characters
//!   elsewhere. They have to be removed as texts.
//! - Whether a text was found at all. A misspelled one changes nothing, and only the counts of
//!   [`RedactionReport`] tell.
//! - Traces that lossy compression left in pixels around a box.
//! - Anything else about removed content that the rest of the document tells.
//!
//! # Limits of layout
//!
//! A table row is not divided between pages. Words are only hyphenated at soft hyphens. Text
//! is drawn in the font it is given, also where that has no glyph. The columns of tables and the
//! labels of lists run from left to right, also for right-to-left text. Named places are on pages
//! instead of in structure elements, which PDF/UA-2 does not allow. The tags of pages inserted
//! into an existing document follow all the tags it had, wherever the pages are.
//!
//! # Creating a document
//!
//! ```no_run
//! use pdf_encryption::EntropySource;
//! use pdf_font::FontSource;
//! use pdf_writer::{
//!     Block, ColorSpec, DocumentBuilder, DocumentMetadata, Flow, List, ListItem, ListNumbering,
//!     PageBands, PageSetup, Paragraph, SaveOptions, StructureElement, StructureRole, TextLink,
//!     TextRun, TextStyle, WriteResult,
//! };
//! use pdf_graphics::{Size, point::Point, rect::Rect};
//!
//! fn create(font: FontSource, entropy: &mut dyn EntropySource) -> WriteResult<Vec<u8>> {
//!     let mut document = DocumentBuilder::new(DocumentMetadata {
//!         title: Some("Report".to_owned()),
//!         language: Some("en-US".to_owned()),
//!         ..DocumentMetadata::default()
//!     });
//!     let font = document.assets().embed_font(font)?;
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
//!     let mut findings = Paragraph::new("Findings are ", body.clone());
//!     findings.runs.push(TextRun {
//!         link: Some(TextLink::to_uri("https://example.com")),
//!         ..TextRun::new("online", body.clone())
//!     });
//!     flow.push(Block::Paragraph(findings));
//!     flow.push(Block::List(List {
//!         numbering: ListNumbering::Decimal,
//!         start: 1,
//!         label_style: body.clone(),
//!         indent: 18.0,
//!         items: vec![ListItem::new(vec![Block::Paragraph(Paragraph::new("One.", body.clone()))])],
//!     }));
//!     let setup = PageSetup::new(Size::A4);
//!     flow.draw_with_bands(&mut document, &setup, &Rect::from([72.0; 4]), |page| {
//!         let text = format!("Page {} of {}", page.number, page.count);
//!         PageBands {
//!             footer: vec![Block::Paragraph(Paragraph::new(text, body.clone()))],
//!             distance: 36.0,
//!             ..PageBands::default()
//!         }
//!     })?;
//!
//!     let mut file = Vec::new();
//!     document.save(&SaveOptions::default(), entropy, &mut file)?;
//!     Ok(file)
//! }
//! ```
//!
//! # Changing what a page draws
//!
//! ```no_run
//! use pdf_document::document::PdfDocument;
//! use pdf_encryption::EntropySource;
//! use pdf_graphics::transform::Transform;
//! use pdf_page_content::{PageObjectKind, TextQuery};
//! use pdf_writer::{ColorSpec, DocumentEditor, ObjectStyle, SaveOptions, WriteResult};
//!
//! fn correct(document: PdfDocument, entropy: &mut dyn EntropySource) -> WriteResult<Vec<u8>> {
//!     let mut editor = DocumentEditor::new(document);
//!     editor.replace_text(0, &TextQuery::exact("Draft"), "Final", None)?;
//!     editor.edit_page_content(0, |page| {
//!         for object in &page.content().objects {
//!             match object.kind {
//!                 PageObjectKind::Image => {
//!                     page.transform(object.id, &Transform::from_translate(0.0, 36.0))?;
//!                 }
//!                 PageObjectKind::Text(_) => page.restyle(object.id, ObjectStyle {
//!                     fill: Some(ColorSpec::Gray(0.2)),
//!                     ..ObjectStyle::default()
//!                 })?,
//!                 _ => {}
//!             }
//!         }
//!         Ok(())
//!     })?;
//!
//!     let mut file = Vec::new();
//!     editor.save_rewritten(&SaveOptions::default(), entropy, &mut file)?;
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
//! use pdf_graphics::{Size, rect::Rect};
//! use pdf_writer::{
//!     Block, ColorSpec, DocumentEditor, Flow, PageSetup, Paragraph, TextStyle, WriteResult,
//! };
//!
//! fn save_changes(
//!     document: PdfDocument,
//!     annotations: &Snapshot<Unsaved>,
//!     font: FontSource,
//!     entropy: &mut dyn EntropySource,
//! ) -> WriteResult<Vec<u8>> {
//!     let mut editor = DocumentEditor::new(document);
//!     let font = editor.assets().embed_font(font)?;
//!     editor.apply_annotations(annotations, Some(font))?;
//!
//!     // Laid out on pages before the first one.
//!     let style = TextStyle { font, size: 11.0, color: ColorSpec::Gray(0.0) };
//!     let mut summary = Flow::default();
//!     summary.push(Block::Paragraph(Paragraph::new("Summary of the review.", style)));
//!     summary.insert(&mut editor, 0, &PageSetup::new(Size::A4), &Rect::from([72.0; 4]))?;
//!
//!     let mut file = Vec::new();
//!     editor.save_incremental(entropy, &mut file)?;
//!     Ok(file)
//! }
//! ```
#![deny(missing_docs)]
#![warn(unreachable_pub)]

mod accessibility_check;
mod adopted_operator;
mod annotation_appearance;
mod annotation_baseline;
mod annotation_builder;
mod annotation_editor;
mod annotation_index;
mod annotation_object;
mod annotation_remover;
mod annotation_store;
mod appearance_box;
mod appearance_frame;
mod appearance_shapes;
mod appearance_text;
mod attachment;
mod button_states;
mod catalog;
mod clip_check;
mod color;
mod common_ends;
mod content_builder;
mod content_canvas;
mod content_edit;
mod content_effects;
mod content_patch;
mod content_rewriter;
mod content_sections;
mod content_splices;
mod content_usage;
mod copied_annotation;
mod copied_document;
mod copied_fields;
mod copied_form_fonts;
mod copied_objects;
mod divided_text;
mod document_assets;
mod document_builder;
mod document_editor;
mod drawing_order;
mod drawn_content;
mod edit_history;
mod edit_step;
mod edited_annotation;
mod edited_annotation_list;
mod edited_annotations;
mod edited_document;
mod edited_field;
mod edited_structure;
mod error;
mod existing_content;
mod fallback_fonts;
mod field_action_entries;
mod field_editor;
mod field_object;
mod field_tree;
mod field_value_entries;
mod file_body;
mod file_output;
mod file_writer;
mod font_choice;
mod form_editor;
mod form_font;
mod form_uses;
mod free_text_entries;
mod graphics_state;
mod image_page;
mod image_replacer;
mod interactive_form;
mod joined_script;
mod layout_area;
mod layout_block;
mod layout_character;
mod layout_drawing;
mod layout_flow;
mod layout_line;
mod layout_line_breaking;
mod layout_line_filler;
mod layout_link;
mod layout_list;
mod layout_page_bands;
mod layout_pagination;
mod layout_paragraph;
mod layout_paragraph_text;
mod layout_style;
mod layout_table;
mod layout_table_columns;
mod layout_table_drawing;
mod layout_table_grid;
mod layout_table_measure;
mod layout_target;
mod layout_text_drawing;
mod marked_page;
mod metadata;
mod new_text;
mod new_text_font;
mod object_changes;
mod object_edit;
mod object_relocation;
mod object_stream_writer;
mod object_writer;
mod outline;
mod output_intent;
mod page;
mod page_content_editor;
mod page_copier;
mod page_editor;
mod page_fonts;
mod page_marks;
mod page_retainer;
mod page_stamps;
mod page_tree;
mod paragraph_edit;
mod paragraph_flow;
mod paragraph_reflow;
mod paragraph_row;
mod paragraph_style;
mod parent_tree;
mod pasted_objects;
mod path_paint;
mod pattern;
mod pdf_date;
mod placed_text;
mod reachable_objects;
mod recognized_line_layout;
mod recognized_text;
mod recognized_text_layer;
mod redaction;
mod redaction_annotations;
mod redaction_area_check;
mod redaction_bytes;
mod redaction_check;
mod redaction_content;
mod redaction_findings;
mod redaction_image_areas;
mod redaction_images;
mod redaction_layout;
mod redaction_markup;
mod redaction_names;
mod redaction_paint;
mod redaction_paths;
mod redaction_patterns;
mod redaction_removals;
mod redaction_report;
mod redaction_request;
mod redaction_search;
mod redaction_sequences;
mod redaction_spacing;
mod redaction_strings;
mod redaction_tags;
mod redaction_tree;
mod redaction_uses;
mod redaction_walk;
mod redaction_walk_images;
mod redaction_walk_paths;
mod redaction_walk_text;
mod redactor;
mod refaced_text;
mod replacement_fonts;
mod replacement_report;
mod resource_builder;
mod revision_trailer;
mod role_map;
mod row_baselines;
mod row_spaces;
mod save_options;
mod signature;
mod signature_editor;
mod signature_field;
mod signature_placeholder;
mod size_reduction;
mod stamp;
mod state_trail;
mod structure_editor;
mod structure_kid;
mod structure_pruner;
mod structure_root;
mod structure_update;
mod structure_writer;
mod suggested_page;
mod suggested_table;
mod tab_order;
mod tag_suggester;
mod tag_suggestion;
mod text_list;
mod text_operators;
mod text_rewriter;
mod unused_resources;
mod watermark;
mod widget_appearance;
mod widget_entries;
mod xmp_document;
mod xmp_packet;

// Documents.
pub use document_assets::DocumentAssets;
pub use document_builder::DocumentBuilder;
pub use document_editor::DocumentEditor;
pub use edit_history::{AppliedChange, DocumentChange, EditHistory};
pub use edit_step::ChangedPages;
pub use error::{WriteError, WriteResult};
pub use image_page::ImagePage;
pub use metadata::DocumentMetadata;
pub use page::{Page, PageSetup};
pub use pdf_date::PdfDate;
pub use pdf_document_edit::page_copy_report::{PageCopyReport, RenamedField};
pub use pdf_object_writer::{
    ObjectRef, ObjectStore, ObjectWriteError, ObjectWriteResult, TextString, ToPdfObject,
};

// Drawing.
pub use color::ColorSpec;
pub use content_canvas::ContentCanvas;
pub use path_paint::{PathFill, PathPaint, PathStroke};

// Existing content.
pub use copied_objects::CopiedObjects;
pub use drawing_order::DrawingOrder;
pub use form_uses::FormUses;
pub use new_text::NewText;
pub use new_text_font::{NewTextFont, NewTextFontOrigin};
pub use object_edit::{ImageFit, ObjectStyle};
pub use page_content_editor::PageContentEditor;
pub use paragraph_edit::ParagraphReplacement;
pub use paragraph_style::{CharacterStyle, ParagraphChanges, StyledCharacters, TextFace};
pub use pdf_font::{FontMatch, FontWeight, SubstituteFont};
pub use replacement_report::{RefusedReplacement, ReplacementReport};

// Page headers, footers and watermarks of existing pages.
pub use stamp::{Stamp, StampKind};
pub use watermark::{Watermark, WatermarkContent};

// Reduction of the file size.
pub use size_reduction::{SizeReduction, SizeReport};

// Redaction.
pub use recognized_text::{RecognizedLine, RecognizedText, RecognizedWord};
pub use redaction::{Redaction, RedactionArea, Retention};
pub use redaction_report::{RedactionProblem, RedactionReport};

// Resources.
pub use graphics_state::{GraphicsState, SoftMask};
pub use pattern::{Gradient, GradientStop, TilingPattern};
pub use pdf_color_space::icc_profile::IccProfile;
pub use pdf_color_space::spot_color::SpotColor;
pub use pdf_image::ImageXObject;
pub use pdf_optional_content::Layer;
pub use pdf_resources::form::FormXObject;

// Text.
pub use pdf_font_embedding::{EmbeddedFont, FontEmbeddingError, FontSet, ShapedGlyph, ShapedText};

// Layout.
pub use layout_flow::{Block, Figure, Flow};
pub use layout_line::{Line, LineRun};
pub use layout_line_breaking::LineBreaker;
pub use layout_link::TextLink;
pub use layout_list::{List, ListItem};
pub use layout_page_bands::{PageBands, PageNumber};
pub use layout_paragraph::{Paragraph, TextRun};
pub use layout_style::{ParagraphStyle, TextStyle};
pub use layout_table::{ColumnWidth, Table, TableCell, TableRow};
pub use pdf_graphics::TextAlignment;

// Navigation and attachments.
pub use attachment::{Attachment, AttachmentRelationship};
pub use outline::{Outline, OutlineItem};

// Logical structure.
pub use pdf_structure::{
    CellSpan, DocumentStructure, HeaderScope, ListNumbering, StructureContent, StructureElement,
    StructureElementId, StructureError, StructurePlace, StructureRole, StructureTree,
};
pub use structure_editor::StructureEditor;
pub use tag_suggestion::{SuggestedArtifacts, SuggestedContent, SuggestedElement, TagSuggestion};

// Annotations and signatures.
pub use annotation_editor::AppliedAnnotations;
pub use annotation_object::AnnotationObject;
pub use pdf_signature::{CertificationLevel, SignatureFormat, SignatureImpact};
pub use signature::{SignatureRequest, Signer};
pub use signature_placeholder::PreparedSignature;
pub use tab_order::TabOrder;

// Saving.
pub use output_intent::OutputIntent;
pub use pdf_encryption::{EncryptionSettings, EntropySource, Permissions};
pub use pdf_filter::encode::CompressionLevel;
pub use pdf_object_writer::PdfVersion;
pub use pdf_standards::{
    AccessibilityFinding, AccessibilityFindingKind, Conformance, ConformanceIssue,
    ConformanceViolation, ReviewTopic,
};
pub use save_options::{FileLayout, SaveOptions};
