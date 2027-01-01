//! GUI-independent annotation editing and validated JSON sidecar storage.
//!
//! Commands atomically update validated state; explicit saves acknowledge storage.
//! Hosts own rendering, hit testing, selection, previews,
//! and conversion into unrotated PDF page user-space coordinates.
#![deny(missing_docs)]

/// Semantic input from the GUI, independent of pointer devices and widgets.
pub mod commands;
/// Ownership boundary for validated live state and persistence proofs.
pub mod engine;
/// Typed failures that preserve validation and storage context.
pub mod error;
/// Committed changes returned to the GUI for refreshing its presentation.
pub mod events;
/// Shared form field definitions, typed values, and completeness issues.
pub mod fields;
/// Owned, serializable sidecar data; deserialization does not establish validity.
pub mod models;
/// Host-provided storage independent of any filesystem or database.
pub mod store;
/// Bindings of page-level widgets to document-level fields.
pub mod widgets;

mod adopted_pages;
mod annotation_content;
/// Annotation payload vocabulary.
pub mod kind;
/// Source snapshots and live annotation capabilities.
pub mod metadata;
/// Owned source PDF annotation types, independent of parser resources.
pub mod pdf_data;
/// Canonical native PDF annotation record and subtype vocabulary.
pub use pdf_data::{
    CaretAnnotation, FreeTextAnnotation, FreeTextDecoration, InkAnnotation, LineAnnotation,
    LinkAnnotation, LinkInteraction, NativeAnnotation, PageAnnotations, PathGeometry,
    PolyPathAnnotation, PopupAnnotation, SourceAnnotation, SquareCircleAnnotation, StampAnnotation,
    TextAnnotation, TextMarkupAnnotation, WidgetAnnotation,
};
/// Device-independent style hosts present.
pub mod style;

mod source_appearance;
mod source_decode;
mod source_decode_actions;
mod source_decode_subtypes;
mod source_decode_widget;
mod source_default_appearance;
/// Shared fields normalized from the widget records that display them.
pub mod source_fields;
mod source_kind;
mod source_note_appearance;
mod source_properties;
mod source_style;

/// The types of actions and the names files give them.
pub mod action_type;
/// Triggers that run annotation actions.
pub mod actions;
mod annotation_display;
/// Edits of annotations and fields that can be undone and made again.
pub mod annotation_edit;
mod annotation_source;
/// Source appearances hosts paint on the page canvas.
pub mod appearance_paint;
/// The cells of comb fields.
pub mod comb_cells;
mod copied_page;
mod document_lookup;
mod document_validation;
mod encode_actions;
mod encode_destinations;
mod encode_entries;
/// Errors of encoding annotations as PDF objects.
pub mod encode_error;
mod encode_field_value;
/// The style of an annotation as entries of its dictionary.
pub mod encode_style_entries;
/// Backend-neutral annotation entries projected into one host viewport.
pub mod entry;
/// How form fields format and calculate their values.
pub mod field_behavior;
/// The values of fields that are calculated from others.
pub mod field_calculator;
/// Dates and times as form fields show them.
pub mod field_date;
/// Numbers as form fields show them.
pub mod field_number;
mod field_redefinition;
/// The scripts that state how fields format and calculate their values.
pub mod field_scripts;
mod field_validation;
mod import;
mod kind_validation;
/// Errors at the backend-neutral annotation layer boundary.
pub mod layer_error;
/// The icon that stands for a text note.
pub mod note_icon;
mod object_identity;
/// Document-owned Core editing with per-viewport prepared entries.
pub mod overlay;
mod projection;
/// Command envelopes and committed edit receipts shared by every host.
pub mod requests;
mod script_call;
/// Session-only annotation storage.
pub mod session_store;
/// Local-unit outlines for annotations drawn by hosts.
pub mod shapes;
/// Annotations that mark text.
pub mod text_markup;
mod validate;
pub mod variable_text;
mod widget_control;

pub use actions::ActionTrigger;
pub use adopted_pages::AdoptedPages;
pub use annotation_edit::AnnotationEdit;
pub use appearance_paint::{PaintedAppearance, PresentationState};
pub use entry::{AnnotationEntry, ControlContent, WidgetControl};
pub use layer_error::{AnnotationLayerError, AnnotationLayerResult};
pub use overlay::{AnnotationOverlay, PreparedAnnotations};
pub use requests::{ActionReceipt, AnnotationCommandRequest, AnnotationReceipt, AnnotationTarget};
pub use session_store::{SessionStorageError, SessionStore};
pub use shapes::{Shape, ShapePaint};
pub use text_markup::TextMarkup;
pub use validate::Validate;
pub use variable_text::VariableText;
