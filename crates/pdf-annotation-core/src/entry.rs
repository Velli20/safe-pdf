//! Backend-neutral annotation entries: Core values projected into one viewport.
use crate::shapes::Shape;
use crate::{
    actions::ActionTrigger,
    fields::{ButtonField, ComboBoxField, FieldId, ListBoxField, OptionId, TextField},
    kind::AnnotationKind,
    models::{AnnotationId, Revision},
    pdf_data::AnnotationAction,
    style::ResolvedStyle,
};
use pdf_graphics::{point::Point, size::Size, transform::Transform};
use serde::{Deserialize, Serialize};

/// The field value a control presents, with the data only its kind of control needs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
pub enum ControlContent {
    /// Free text value.
    Text {
        /// Text mode, length limit, and current value.
        field: TextField,
        /// Inset, in page units, of the box a canvas-painted value is laid out in from each
        /// side of the widget: the border width, doubled for a beveled or inset border.
        /// Zero when the canvas does not paint the live value.
        text_inset: f32,
        /// The number of equally wide cells a comb field spaces its characters into, one
        /// each; `None` for other text fields.
        comb: Option<u32>,
    },
    /// Independent checkbox.
    Checkbox {
        /// Whether the control is on.
        checked: bool,
    },
    /// One option of a checkbox group.
    CheckboxGroup {
        /// Option this widget toggles within the group.
        option: Option<OptionId>,
        /// Whether the control is on.
        checked: bool,
    },
    /// One option of a radio group.
    Radio {
        /// Option this widget toggles within the group.
        option: Option<OptionId>,
        /// Whether the control is on.
        checked: bool,
    },
    /// Scrollable list of options.
    ListBox {
        /// Options and current selection.
        field: ListBoxField,
        /// Index of the first visible option.
        top_index: u32,
    },
    /// Drop-down, optionally editable.
    ComboBox {
        /// Options, editability, and current value.
        field: ComboBoxField,
        /// Inset of a canvas-painted value, as for [`Self::Text`].
        text_inset: f32,
    },
    /// Push button.
    Button(ButtonField),
}

/// Native control derived from a widget's resolved Core field; hosts never read PDF flags.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct WidgetControl {
    /// Shared field this widget edits.
    pub field: FieldId,
    /// Accessible label.
    pub label: String,
    /// Whether the field requires a value.
    pub required: bool,
    /// Counterclockwise content rotation in degrees from the source appearance.
    pub rotation: i32,
    /// Whether the host paints the source appearance on the page canvas, with a text-entry
    /// widget's live value, leaving the control a transparent hit and input target until a
    /// text entry is focused for editing.
    pub painted: bool,
    /// The value presented and the kind of control presenting it.
    pub content: ControlContent,
}

/// One Core annotation projected into logical device coordinates for a host to present.
///
/// Geometry inside `content` stays in page user space; `origin`, `size`, and
/// `transform` describe the annotation-local box the host draws into. Hosts build
/// their controls and visuals from the Core payload without interpreting PDF data;
/// retained source records and field definitions stay in the overlay.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct AnnotationEntry {
    /// Core identity the host echoes back in command targets.
    pub id: AnnotationId,
    /// Zero-based page containing the annotation.
    pub page: u32,
    /// Live Core payload.
    pub content: AnnotationKind,
    /// Live presentation style resolved from Core state and retained source data.
    pub style: ResolvedStyle,
    /// Host-owned action notification; links fall back to their destination.
    pub action: Option<AnnotationAction>,
    /// Triggers that run an action; the host reports only these through `perform_action`.
    pub triggers: Vec<ActionTrigger>,
    /// Live Unicode contents.
    pub text: String,
    /// Displayed subtype name.
    pub subtype: String,
    /// Why the host should show a placeholder instead of `annotation.content`.
    pub unsupported: Option<String>,
    /// Page-space bottom-left corner of the `size` box; local coordinates are
    /// `[x - origin.x, origin.y + size.height - y]`.
    pub origin: Point,
    /// Local page-unit width and height.
    pub size: Size,
    /// Local top-left to device affine matrix.
    pub transform: Transform,
    /// Preserve physical size under zoom.
    pub no_zoom: bool,
    /// Preserve orientation under rotation.
    pub no_rotate: bool,
    /// Permit host dragging.
    pub draggable: bool,
    /// Permit editing the content: the FreeText editor, or a widget's field value.
    pub editable: bool,
    /// Show this entry.
    pub visible: bool,
    /// Permit pointer interaction.
    pub interactive: bool,
    /// Document revision that last changed this annotation or its field.
    pub modified_revision: Revision,
    /// Decoded stamp name or note icon name; empty for other kinds.
    pub label: String,
    /// Validated `http`, `https`, or `mailto` link target.
    pub href: Option<String>,
    /// Whether a popup on this page names this annotation as its parent.
    pub has_popup: bool,
    /// Native control for widgets bound to a supported field.
    pub control: Option<WidgetControl>,
    /// Whether the host draws this entry's source appearance into the entry itself,
    /// rendered on request for the entry's id, in place of a label.
    pub artwork: bool,
    /// Whether the page canvas paints this entry's source appearance at its source
    /// rectangle. The host shows the entry's shapes only while dragging it, since the
    /// canvas keeps the appearance in place until the move commits.
    pub painted: bool,
    /// Local-unit outlines for markup, ink, and geometric annotations; `None` for kinds
    /// with native presentation.
    pub shapes: Option<Vec<Shape>>,
}
