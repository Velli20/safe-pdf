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
/// Changes to a document that can be undone and saved.
pub mod edit_session;
/// Browser integration errors.
pub mod error;
/// Concrete WASM exports for annotations and text selection.
pub mod interop;
/// Content rendering and separate annotation preparation.
pub mod page_renderer;
/// CSS layout around shared page and canvas viewports.
pub mod viewport;
/// The document that a browser host opens, renders, edits and saves.
pub mod web_document;

pub use annotation_entry::{WebAnnotationEntry, WebCss};
pub use annotation_overlay::{PreparedAnnotationOverlay, WebAnnotationOverlay};
pub use content_command::{ContentItem, WebContentCommand};
pub use edit_session::EditSession;
pub use error::WebError;
pub use page_renderer::{FieldFont, WebPageOutput, WebPageRenderer};
pub use viewport::WebViewport;
pub use web_document::WebDocument;
