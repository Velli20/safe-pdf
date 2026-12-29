//! Core-owned annotation vocabulary: what each kind holds beyond common content.

use serde::{Deserialize, Serialize};
use std::{borrow::Cow, sync::Arc};

use crate::{
    error::ValidationError,
    fields::FieldId,
    models::{AnnotationId, Point, Quad},
    pdf_data::{
        CaretAnnotation, FreeTextDecoration, LineEndingStyle, LinkInteraction, PathGeometry,
        TextAnnotation,
    },
    widgets::WidgetBinding,
};
use pdf_graphics::{Bounds, Translate, polyline::Polyline, rect::Rect};

/// Core-owned annotation vocabulary; future variants can extend the boundary.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
#[non_exhaustive]
pub enum AnnotationKind {
    /// Text-selection regions rendered as a highlight, as nonempty convex quads.
    Highlight(Vec<Quad>),
    /// Anchored textual comment with its icon, open state and review state.
    TextNote(TextAnnotation),
    /// Completed freehand paths: open strokes of at least two points each; empty only for
    /// source ink drawn from its appearance.
    Ink(Vec<Polyline>),
    /// Page-local native control bound to a shared document field.
    Widget(WidgetBinding),
    /// Styled page text; rich variants are retained without a plain-text editor.
    FreeText(FreeTextDecoration),
    /// Interaction regions and host-owned navigation metadata; Core executes no actions.
    Link(LinkInteraction),
    /// Straight line with exactly two vertices.
    Line(PathGeometry),
    /// Rectangle filling its bounds.
    Square,
    /// Ellipse enclosed by its bounds.
    Circle,
    /// Closed path with at least three vertices; closure is implicit.
    Polygon(PathGeometry),
    /// Open path with at least two vertices.
    PolyLine(PathGeometry),
    /// Underlined text-selection regions.
    Underline(Vec<Quad>),
    /// Wavy underline regions.
    Squiggly(Vec<Quad>),
    /// Strikeout regions.
    StrikeOut(Vec<Quad>),
    /// Original name bytes of a standard or custom stamp; empty when unnamed.
    Stamp(Arc<[u8]>),
    /// Caret metadata retained for host inspection.
    Caret(CaretAnnotation),
    /// Popup attached to an optional live annotation on the same page.
    Popup {
        /// Live parent identity, distinct from retained PDF object references.
        parent: Option<AnnotationId>,
        /// Initial visibility requested from the host.
        open: bool,
    },
    /// Unknown subtype preserved without approximating its semantics.
    Unknown {
        /// Original subtype name bytes.
        subtype: Vec<u8>,
    },
}

/// Names of the standard rubber stamps.
const STANDARD_STAMP_NAMES: &[&[u8]] = &[
    b"Approved",
    b"Experimental",
    b"NotApproved",
    b"AsIs",
    b"Expired",
    b"NotForPublicRelease",
    b"Confidential",
    b"Final",
    b"Sold",
    b"Departmental",
    b"ForComment",
    b"TopSecret",
    b"Draft",
    b"ForPublicRelease",
];

impl AnnotationKind {
    /// Describe why legacy native presentation cannot faithfully display this payload.
    /// Returns `None` for supported payloads.
    pub fn unsupported_reason(&self) -> Option<&'static str> {
        match self {
            Self::FreeText(v) if !v.is_plain() => {
                Some("Rich text, callouts, and free-text border effects are not supported")
            }
            Self::Line(v) | Self::Polygon(v) | Self::PolyLine(v)
                if v.endings
                    .iter()
                    .flatten()
                    .any(|e| matches!(e, LineEndingStyle::Unknown(_))) =>
            {
                Some("Unsupported line ending")
            }
            Self::Stamp(name) if !STANDARD_STAMP_NAMES.contains(&&**name) => {
                Some("Custom stamp artwork")
            }
            Self::Caret(_) | Self::Unknown { .. } => Some("Unsupported annotation subtype"),
            _ => None,
        }
    }

    /// PDF `/Subtype` name of this payload; unknown subtypes keep their retained name.
    pub fn subtype_name(&self) -> Cow<'_, str> {
        match self {
            Self::Unknown { subtype } => String::from_utf8_lossy(subtype),
            Self::Highlight(_) => Cow::Borrowed("Highlight"),
            Self::TextNote(_) => Cow::Borrowed("Text"),
            Self::Ink(_) => Cow::Borrowed("Ink"),
            Self::Widget(_) => Cow::Borrowed("Widget"),
            Self::FreeText(_) => Cow::Borrowed("FreeText"),
            Self::Link(_) => Cow::Borrowed("Link"),
            Self::Line(_) => Cow::Borrowed("Line"),
            Self::Square => Cow::Borrowed("Square"),
            Self::Circle => Cow::Borrowed("Circle"),
            Self::Polygon(_) => Cow::Borrowed("Polygon"),
            Self::PolyLine(_) => Cow::Borrowed("PolyLine"),
            Self::Underline(_) => Cow::Borrowed("Underline"),
            Self::Squiggly(_) => Cow::Borrowed("Squiggly"),
            Self::StrikeOut(_) => Cow::Borrowed("StrikeOut"),
            Self::Stamp(_) => Cow::Borrowed("Stamp"),
            Self::Caret(_) => Cow::Borrowed("Caret"),
            Self::Popup { .. } => Cow::Borrowed("Popup"),
        }
    }

    /// Whether this is a geometric shape: a square, circle, line, polygon or polyline.
    pub(crate) fn is_shape(&self) -> bool {
        matches!(
            self,
            Self::Square | Self::Circle | Self::Line(_) | Self::Polygon(_) | Self::PolyLine(_)
        )
    }

    /// Whether this marks up text: a highlight, underline, squiggly underline or strikeout.
    pub(crate) fn is_text_markup(&self) -> bool {
        matches!(
            self,
            Self::Highlight(_) | Self::Underline(_) | Self::Squiggly(_) | Self::StrikeOut(_)
        )
    }

    /// Whether a host may offer dragging for this kind: shapes, highlights, notes, ink, free
    /// text and stamps. The other kinds stay where the document places them.
    pub(crate) fn is_draggable(&self) -> bool {
        if self.is_shape() {
            return true;
        }
        matches!(
            self,
            Self::Highlight(_)
                | Self::TextNote(_)
                | Self::Ink(_)
                | Self::FreeText(_)
                | Self::Stamp(_)
        )
    }

    /// Quadrilateral regions of markup and links; `None` for payloads without quads.
    pub fn quads(&self) -> Option<&[Quad]> {
        match self {
            Self::Highlight(v) | Self::Underline(v) | Self::Squiggly(v) | Self::StrikeOut(v) => {
                Some(v)
            }
            Self::Link(v) => v.quads.as_deref(),
            _ => None,
        }
    }

    /// Field a widget is bound to; `None` for every other payload.
    pub fn bound_field(&self) -> Option<FieldId> {
        self.binding().map(WidgetBinding::field)
    }

    /// What a widget displays; `None` for every other payload.
    pub(crate) fn binding(&self) -> Option<WidgetBinding> {
        match self {
            Self::Widget(binding) => Some(*binding),
            _ => None,
        }
    }

    /// Live parent of a popup; `None` for parentless popups and other payloads.
    pub fn popup_parent(&self) -> Option<AnnotationId> {
        match self {
            Self::Popup { parent, .. } => *parent,
            _ => None,
        }
    }

    /// Decoded stamp name or note icon name; empty for other payloads.
    pub fn label(&self) -> String {
        match self {
            Self::Stamp(name) => String::from_utf8_lossy(name).into_owned(),
            Self::TextNote(v) => {
                String::from_utf8_lossy(v.name.as_deref().unwrap_or_default()).into_owned()
            }
            _ => String::new(),
        }
    }

    /// The rectangle spanned by markup quads, or by ink strokes reaching
    /// `stroke_overhang` beyond their points. Unknown subtypes get a unit rectangle.
    ///
    /// # Errors
    /// Returns `InvalidQuads` for markup without quads, `InvalidInk` for ink without
    /// strokes, and `InvalidBounds` for kinds that only a stored rectangle can place.
    pub(crate) fn geometry_bounds(&self, stroke_overhang: f32) -> Result<Rect, ValidationError> {
        match self {
            Self::Highlight(v) | Self::Underline(v) | Self::Squiggly(v) | Self::StrikeOut(v) => {
                v.bounds().ok_or(ValidationError::InvalidQuads)
            }
            Self::Ink(v) => {
                let points = v.bounds().ok_or(ValidationError::InvalidInk)?;
                Ok(points.inset(-stroke_overhang))
            }
            Self::Unknown { .. } => Ok(Rect::UNIT_RECT),
            _ => Err(ValidationError::InvalidBounds),
        }
    }

    /// Moves the geometry this payload holds by `delta`; kinds placed by their bounds alone
    /// hold none.
    pub(crate) fn translate(&mut self, delta: Point) {
        match self {
            Self::Highlight(v) | Self::Underline(v) | Self::Squiggly(v) | Self::StrikeOut(v) => {
                v.translate(delta);
            }
            Self::Ink(v) => v.translate(delta),
            Self::FreeText(v) => v.callout.translate(delta),
            Self::Link(v) => v.quads.translate(delta),
            Self::Line(v) | Self::Polygon(v) | Self::PolyLine(v) => v.vertices.translate(delta),
            Self::TextNote(_)
            | Self::Widget(_)
            | Self::Square
            | Self::Circle
            | Self::Stamp(_)
            | Self::Caret(_)
            | Self::Popup { .. }
            | Self::Unknown { .. } => {}
        }
    }
}
