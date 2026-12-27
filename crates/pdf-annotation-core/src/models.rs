//! Wire data is deliberately distinct from engine-owned, validated state.

use serde::{Deserialize, Serialize};

use crate::fields::Field;
use crate::kind::AnnotationKind;
use crate::style::ResolvedStyle;
use pdf_graphics::rect::Rect;

/// Current sidecar schema; version ten stores bounds, style and text once per
/// annotation, beside its payload, and records whether an edit changed them.
pub const SCHEMA_VERSION: u32 = 10;

/// Host-supplied identity associating a sidecar with one PDF document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct DocumentId(pub String);

/// Engine-allocated identity, unique within a document and never reused there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct AnnotationId(pub u32);

/// Zero-based index into the host document's pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct PageIndex(pub u32);

/// Monotonically increasing document edit revision; overflow must be rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct Revision(pub u32);

/// Position in unrotated PDF page user space, before any viewport transform.
pub type Point = pdf_graphics::point::Point<f32>;

/// Convex highlight region with four distinct corners in perimeter order.
pub type Quad = pdf_graphics::quad::Quad<f32>;

/// Placement, style, text and payload of one annotation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct AnnotationContent {
    /// Page-space rectangle of the annotation; `None` for payloads whose own geometry
    /// places them. Translations move it together with that geometry.
    pub bounds: Option<Rect>,
    /// Live presentation style; its opacity is the annotation opacity.
    pub style: ResolvedStyle,
    /// Live Unicode text; may be empty.
    pub text: String,
    /// What distinguishes this kind of annotation from the others.
    pub payload: AnnotationKind,
}

/// Creation input without an identity, which only Core allocates.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct NewAnnotation {
    /// Live capabilities and retained source information; defaults suit new overlays.
    #[serde(default)]
    pub metadata: crate::metadata::AnnotationMetadata,
    /// Page receiving the annotation.
    pub page: PageIndex,
    /// Geometry, content, and styling to validate before insertion.
    pub content: AnnotationContent,
}

/// Owned annotation record used in snapshots and borrowed GUI views.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct Annotation {
    /// Live capabilities and retained source information; defaults suit new overlays.
    #[serde(default)]
    pub metadata: crate::metadata::AnnotationMetadata,
    /// Stable identity within the containing document.
    pub id: AnnotationId,
    /// Page containing all of this annotation's geometry.
    pub page: PageIndex,
    /// Placement, style, text and typed payload.
    pub content: AnnotationContent,
    /// Whether an edit has changed `content` since the annotation was created.
    pub content_edited: bool,
}

/// Host knowledge used to validate sidecar association and page references.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct DocumentDescriptor {
    /// Stable identity supplied by the host, such as its document fingerprint.
    pub id: DocumentId,
    /// Number of pages; annotation indices must be smaller than this value.
    pub page_count: u32,
}

/// Versioned sidecar DTO; constructing or deserializing it does not validate it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct DocumentData {
    /// Supported wire schema is [`SCHEMA_VERSION`]; older schemas need migration.
    pub schema_version: u32,
    /// Document association checked against the host when loading.
    pub document: DocumentDescriptor,
    /// Revision represented by this complete snapshot.
    pub revision: Revision,
    /// Next unused ID, greater than every allocated ID, including deleted IDs.
    pub next_annotation_id: u32,
    /// Next unused field ID, greater than all allocated field IDs, including deleted IDs.
    pub next_field_id: u32,
    /// Shared fields in insertion order with unique identities; unused fields are allowed.
    pub fields: Vec<Field>,
    /// Annotation records in stable insertion order, with unique identities.
    pub annotations: Vec<Annotation>,
}

impl Annotation {
    /// Replaces the content, recording whether that changes it.
    pub(crate) fn set_content(&mut self, content: AnnotationContent) {
        self.content_edited |= self.content != content;
        self.content = content;
    }

    /// Retained PDF record this annotation was adopted from; absent for host-created ones.
    pub fn source(&self) -> Option<&crate::pdf_data::SourceAnnotation> {
        self.metadata.source.as_deref()
    }

    /// Whether this widget may edit `field`'s value: the field is not read-only and
    /// live flags permit content edits. False for non-widget payloads.
    pub fn can_edit_field(&self, field: &Field) -> bool {
        matches!(self.content.payload, AnnotationKind::Widget(_))
            && !field.definition.read_only
            && self.metadata.can_edit_contents()
    }

    /// Current host-owned action: a link's own navigation, else the metadata action.
    /// Returning it never executes it.
    pub fn action(&self) -> Option<crate::pdf_data::AnnotationAction> {
        match &self.content.payload {
            AnnotationKind::Link(link) => link.resolved_action(),
            _ => self.metadata.action.as_deref().cloned(),
        }
    }

    /// Whether live flags and subtype permit legacy-style interactive dragging.
    /// Core's existing highlight translation capability is preserved. Form widgets stay
    /// fixed while filling, as in other viewers; Core can still move them programmatically.
    pub fn can_translate(&self) -> bool {
        if !self.metadata.can_translate() || self.is_drawn_from_appearance() {
            return false;
        }
        self.content.payload.is_draggable()
    }

    /// Whether plain FreeText content can be edited without changing style or geometry.
    /// Checks live visibility/read-only/locked-contents flags.
    pub fn can_edit_free_text(&self) -> bool {
        let AnnotationKind::FreeText(decoration) = &self.content.payload else {
            return false;
        };
        decoration.is_plain() && self.metadata.can_edit_contents()
    }

    /// Whether the host may edit the content: plain free text, or a widget's field value.
    pub(crate) fn editable(&self, field: Option<&Field>) -> bool {
        match (&self.content.payload, field) {
            (AnnotationKind::FreeText(_), _) => self.can_edit_free_text(),
            (AnnotationKind::Widget(_), Some(field)) => self.can_edit_field(field),
            _ => false,
        }
    }
}
