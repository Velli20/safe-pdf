#![warn(missing_docs)]
#![forbid(unsafe_code)]
//! Browser page orchestration, annotation presentation, and interaction adapters.

/// Entries extended with ready-to-assign CSS.
pub mod annotation_entry;
/// Browser adapter around the renderer's annotation overlay.
pub mod annotation_overlay;
/// The browser's random number generator.
mod browser_entropy;
/// Requests to change what pages draw, and what can be changed.
pub mod content_command;
/// The page or form whose content is changed.
pub mod content_target;
/// Content that was copied to be pasted.
pub mod copied_content;
/// Copies of pages that were added to a document.
pub mod copied_pages;
/// The places that bookmarks and links lead to.
pub mod document_navigation;
/// Signing with keys that stay with the host.
pub mod document_signing;
/// Changes to a document that can be undone and saved.
pub mod edit_session;
/// Browser integration errors.
pub mod error;
/// Requests about the values and the order of form fields.
pub mod form_command;
/// Concrete WASM exports for annotations and text selection.
pub mod interop;
/// Shapes and fonts of content that is added to pages.
pub mod new_content;
/// Requests to move, turn, crop and remove pages.
pub mod page_command;
/// The order of the pages while they are edited.
pub mod page_order;
mod page_reading;
/// Content rendering and separate annotation preparation.
pub mod page_renderer;
/// Scanned pages, and the text that the host recognized on them.
pub mod page_scan;
/// Paragraphs of text, and the places of carets in them.
pub mod paragraph;
/// Requests to change the look of paragraphs, and to correct how they were found.
pub mod paragraph_change;
/// Requests to remove content for good, and what was removed.
pub mod redaction;
/// What is found out about the signatures of a document.
pub mod signature_report;
/// Requests to mark the selected text, and what they create.
pub mod text_markup_command;
/// Text in paragraphs that is found and replaced.
pub mod text_replacement;
/// Requests to search pages, and what was found.
pub mod text_search;
/// CSS layout around shared page and canvas viewports.
pub mod viewport;
/// Accessibility auditing, metadata editing, and encrypted save options.
pub mod web_audit;
/// Text and pixel comparison of documents.
pub mod web_compare;
/// File-size reduction and optimization.
pub mod web_compress;
/// Creating new PDF documents from images or Markdown.
pub mod web_create;
/// The document that a browser host opens, renders, edits and saves.
pub mod web_document;
/// Exporting documents to Markdown, Word, and plain text.
pub mod web_export;
/// Areas of text on pages.
pub mod web_quad;
/// Watermarks, page headers and footers, and stamps.
pub mod web_stamps;

pub use annotation_entry::{WebAnnotationEntry, WebCss};
pub use annotation_overlay::{PreparedAnnotationOverlay, WebAnnotationOverlay};
pub use content_command::{ContentItem, WebContentCommand, WebDrawingOrder};
pub use content_target::WebContentTarget;
pub use copied_content::WebCopiedContent;
pub use copied_pages::{CopiedFieldName, CopiedPages};
pub use document_navigation::{WebBookmark, WebDestination};
pub use document_signing::{WebPreparedSignature, WebSignatureRequest};
pub use edit_session::EditSession;
pub use error::WebError;
pub use form_command::{WebFormDataFormat, WebFormFillReport, WebRejectedValue, WebTabOrder};
pub use new_content::{WebFont, WebFontFamily, WebShape, WebShapePaint};
pub use page_command::WebPageCommand;
pub use page_order::PageOrder;
pub use page_renderer::{FieldFont, WebPageOutput, WebPageRenderer};
pub use page_scan::{
    WebPageScan, WebRecognizedArea, WebRecognizedLine, WebRecognizedText, WebRecognizedWord,
    measure_skew,
};
pub use paragraph::{WebParagraph, WebParagraphId, WebParagraphReplacement, WebParagraphText};
pub use paragraph_change::{
    WebAlignment, WebCharacterStyle, WebFontWeight, WebParagraphChange, WebParagraphCorrection,
    WebParagraphCorrections, WebStyledCharacters,
};
pub use redaction::{RedactedDocument, WebRedaction, WebRedactionArea};
pub use signature_report::{
    WebRemovedSignature, WebSignature, WebSignatureImpact, WebSignatureValidation,
};
pub use text_markup_command::{CreatedMarkup, PageTextArea, WebPageTextArea, WebTextMarkup};
pub use text_replacement::{
    WebParagraphMatch, WebParagraphSpan, WebRefusedReplacement, WebReplacementReport,
};
pub use text_search::{WebTextMatch, WebTextQuery};
pub use viewport::WebViewport;
pub use web_audit::{
    WebAccessibilityFinding, WebAccessibilityReport, WebDocumentMetadata, WebSaveCompression,
    WebSaveOptions, WebSavePermissions,
};
pub use web_compare::{
    WebAppearanceTolerance, WebCompareSummary, WebComparedPage, WebDiffRegion,
    WebImageComparisonReport, WebTextChange, WebTextComparisonReport, compare_page_images,
};
pub use web_compress::{
    WebCompressOptions, WebCompressedDocument, WebCompressionPreset, WebCompressionReport,
};
pub use web_create::{
    WebCreateFromImagesOptions, WebCreateFromMarkdownOptions, WebDocumentPageSize,
    WebImagePageSize, create_pdf_from_images, create_pdf_from_markdown,
};
pub use web_document::WebDocument;
pub use web_export::{WebExportOptions, WebExportedImage, WebMarkdownExport};
pub use web_quad::WebQuad;
pub use web_stamps::{
    WebHeaderFooterOptions, WebRemoveStampsOptions, WebStampInfo, WebWatermarkLayer,
    WebWatermarkOptions,
};
