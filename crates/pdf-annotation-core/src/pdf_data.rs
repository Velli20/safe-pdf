//! Owned PDF metadata. These values retain source information without resolving resources.
//! Raw byte fields are never interpreted as UTF-8 merely to serialize them.
use std::sync::Arc;

use crate::{metadata::AnnotationFlags, models::Quad, style::Alignment};
use pdf_graphics::{AlphaConstant, DashPattern, color::Color, polyline::Polyline, rect::Rect};
use pdf_object_reader::{LazyHandle, pdf_name::PdfName};
use pdf_optional_content::{OcgState, OptionalContentMembership};
use pdf_resources::form::FormXObject;

bitflags::bitflags! {
    /// Widget form field flags parsed from the inherited `/Ff` entry.
    ///
    /// Unknown bits are preserved with `from_bits_retain` so future PDF flags
    /// round-trip without being dropped.
    #[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub struct WidgetFieldFlags: i32 {
        /// The user may not change the value of the field.
        const READ_ONLY = 1 << 0;
        /// The field must have a value when the form is submitted.
        const REQUIRED = 1 << 1;
        /// The text field may contain multiple lines.
        const MULTILINE = 1 << 12;
        /// The text field is a password field whose value is not echoed.
        const PASSWORD = 1 << 13;
        /// A selected radio button may not be toggled off by user interaction.
        const NO_TOGGLE_TO_OFF = 1 << 14;
        /// The widget belongs to a radio button field.
        const RADIO_BUTTON = 1 << 15;
        /// The widget is a push button.
        const PUSH_BUTTON = 1 << 16;
        /// The choice field is a combo box rather than a listbox.
        const COMBO_BOX = 1 << 17;
        /// The combo box accepts a typed value besides its listed options.
        const EDIT = 1 << 18;
        /// The choice field permits more than one selected option.
        const MULTI_SELECT = 1 << 21;
        /// The text field is divided into `/MaxLen` equally spaced character cells.
        const COMB = 1 << 24;
        /// Radio buttons with the same on-state value change in unison.
        const RADIOS_IN_UNISON = 1 << 25;
    }
}

impl serde::Serialize for WidgetFieldFlags {
    /// Serializes the raw `/Ff` integer so unknown bits survive the wire format.
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_i32(self.bits())
    }
}

impl<'de> serde::Deserialize<'de> for WidgetFieldFlags {
    /// Deserializes the raw `/Ff` integer, retaining bits unknown to this version.
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        i32::deserialize(deserializer).map(Self::from_bits_retain)
    }
}

/// Owned AnnotationBorder data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct AnnotationBorder {
    /// Horizontal corner radius.
    pub horizontal_radius: f32,
    /// Vertical corner radius.
    pub vertical_radius: f32,
    /// Border width.
    pub width: f32,
    /// Optional validated dash pattern; `None` is a solid border.
    pub dash_pattern: Option<DashPattern>,
}

/// Owned BorderStyle data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct BorderStyle {
    /// Border width.
    pub width: Option<f32>,
    /// Border style name.
    pub style: Option<BorderStyleName>,
    /// Optional validated `/D` dash pattern, starting at phase 0.
    pub dash_pattern: Option<DashPattern>,
}

/// Owned BorderStyleName data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub enum BorderStyleName {
    /// Solid line.
    Solid,
    /// Dashed line.
    Dashed,
    /// Beveled border.
    Beveled,
    /// Inset border.
    Inset,
    /// Underline border.
    Underline,
    /// A vendor or future border style.
    Unknown(Vec<u8>),
}

/// Owned BorderEffect data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct BorderEffect {
    /// The effect style.
    pub style: Option<BorderEffectStyle>,
    /// The intensity.
    pub intensity: Option<f64>,
}

/// Owned BorderEffectStyle data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub enum BorderEffectStyle {
    /// No border effect.
    None,
    /// A cloudy border effect.
    Cloudy,
    /// A vendor or future border effect.
    Unknown(Vec<u8>),
}

/// Owned CaretSymbolStyle data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub enum CaretSymbolStyle {
    /// Insert text marker.
    P,
    /// No marker.
    None,
    /// A vendor or future caret symbol style.
    Unknown(Vec<u8>),
}

/// Owned LineEndingStyle data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub enum LineEndingStyle {
    /// A butt end.
    Butt,
    /// A circular end.
    Circle,
    /// A diamond end.
    Diamond,
    /// An open arrow end.
    OpenArrow,
    /// A closed arrow end.
    ClosedArrow,
    /// No end marker.
    None,
    /// A square end.
    Square,
    /// A slashed end.
    Slash,
    /// A vendor or future line ending style.
    Unknown(Vec<u8>),
}

/// Owned LinkHighlightMode data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub enum LinkHighlightMode {
    /// Invert the annotation appearance.
    Invert,
    /// Outline the annotation.
    Outline,
    /// Push the annotation.
    Push,
    /// Toggle no highlight.
    None,
    /// Use the display rectangle.
    Toggle,
    /// A vendor or future mode.
    Unknown(Vec<u8>),
}

/// Owned AppearanceCharacteristics data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct AppearanceCharacteristics {
    /// The rotation in degrees.
    pub rotation: Option<i32>,
    /// The border color.
    pub border_color: Option<Color>,
    /// The background color.
    pub background_color: Option<Color>,
    /// The normal caption.
    pub normal_caption: Option<Arc<[u8]>>,
    /// The rollover caption.
    pub rollover_caption: Option<Arc<[u8]>>,
    /// The alternate caption.
    pub alternate_caption: Option<Arc<[u8]>>,
}

/// An `/AP` appearance dictionary, whose streams are referred to by an `S`: those of a
/// source PDF by a handle that decodes them when they are drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct AppearanceDictionary<S = LazyHandle<FormXObject>> {
    /// The `/N` appearance, kept for hosts that paint it.
    pub normal: Option<AppearanceStreams<S>>,
    /// The `/D` appearance shown while the annotation is pressed.
    pub down: Option<AppearanceStreams<S>>,
}

/// An `/AP` entry: one appearance stream, or appearance streams keyed by state name.
#[derive(Clone, Debug, PartialEq)]
pub enum AppearanceStreams<S = LazyHandle<FormXObject>> {
    /// A single appearance stream drawn whatever the state.
    Stream(S),
    /// Appearance streams by state name, in key order.
    States(Vec<AppearanceState<S>>),
}

/// One named state of an `/AP` state dictionary.
#[derive(Clone, Debug, PartialEq)]
pub struct AppearanceState<S = LazyHandle<FormXObject>> {
    /// The state name.
    pub name: PdfName,
    /// The state's appearance stream.
    pub stream: S,
}

/// Owned FileSpecification data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub enum FileSpecification {
    /// A file specification dictionary.
    Dictionary(Box<FileSpecificationDictionary>),
    /// A direct path string.
    Path(Arc<[u8]>),
}

/// Owned FileSpecificationDictionary data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct FileSpecificationDictionary {
    /// The file system name.
    pub file_system: Option<Arc<[u8]>>,
    /// The platform-independent file name.
    pub file_name: Option<Arc<[u8]>>,
    /// The Unicode file name.
    pub unicode_file_name: Option<Arc<[u8]>>,
    /// The macOS file name.
    pub mac_file_name: Option<Arc<[u8]>>,
    /// The DOS file name.
    pub dos_file_name: Option<Arc<[u8]>>,
    /// The Unix file name.
    pub unix_file_name: Option<Arc<[u8]>>,
    /// Whether the file is volatile.
    pub volatile: Option<bool>,
}

/// Owned AnnotationDestination data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub enum AnnotationDestination {
    /// A named destination.
    Named {
        /// Raw destination name bytes.
        name: Arc<[u8]>,
    },
    /// An explicit destination array.
    Explicit(Box<ExplicitDestination>),
}

/// Owned DestinationTarget data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub enum DestinationTarget {
    /// A null page target; the destination names no page.
    Null,
    /// A direct page dictionary; the host resolves it in the document model.
    Dictionary,
    /// A page reference into the containing source PDF.
    Reference {
        /// PDF object number, distinct from Core annotation and field identities.
        number: u32,
        /// PDF generation number.
        generation: u16,
    },
    /// A zero-based page index, used by remote (`GoToR`) destinations.
    PageIndex {
        /// Page index within the target document.
        index: u32,
    },
}

/// Owned ExplicitDestination data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub enum ExplicitDestination {
    /// `/XYZ` destination.
    Xyz {
        /// The page target.
        page: DestinationTarget,
        /// Left coordinate.
        left: Option<f64>,
        /// Top coordinate.
        top: Option<f64>,
        /// Zoom factor.
        zoom: Option<f64>,
    },
    /// `/Fit` destination.
    Fit {
        /// The page target.
        page: DestinationTarget,
    },
    /// `/FitH` destination.
    FitH {
        /// The page target.
        page: DestinationTarget,
        /// Top coordinate.
        top: Option<f64>,
    },
    /// `/FitV` destination.
    FitV {
        /// The page target.
        page: DestinationTarget,
        /// Left coordinate.
        left: Option<f64>,
    },
    /// `/FitR` destination.
    FitR {
        /// The page target.
        page: DestinationTarget,
        /// Left coordinate.
        left: f64,
        /// Bottom coordinate.
        bottom: f64,
        /// Right coordinate.
        right: f64,
        /// Top coordinate.
        top: f64,
    },
    /// `/FitB` destination.
    FitB {
        /// The page target.
        page: DestinationTarget,
    },
    /// `/FitBH` destination.
    FitBH {
        /// The page target.
        page: DestinationTarget,
        /// Top coordinate.
        top: Option<f64>,
    },
    /// `/FitBV` destination.
    FitBV {
        /// The page target.
        page: DestinationTarget,
        /// Left coordinate.
        left: Option<f64>,
    },
}

/// One `/T` entry of a hide action.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub enum HideTarget {
    /// The fully qualified name of a field, whose widgets and descendants are targeted.
    FieldName(Arc<[u8]>),
    /// The indirect object number of an annotation or field dictionary.
    Object {
        /// The object number.
        number: u32,
    },
    /// A direct dictionary, which has no identity to match an annotation by.
    Unresolved,
}

/// Actions a widget's `/AA` dictionary runs on pointer and focus triggers.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct WidgetAdditionalActions {
    /// `/E`: the pointer enters the annotation.
    pub cursor_enter: Option<AnnotationAction>,
    /// `/X`: the pointer leaves the annotation.
    pub cursor_exit: Option<AnnotationAction>,
    /// `/D`: a pointer button is pressed inside the annotation.
    pub mouse_down: Option<AnnotationAction>,
    /// `/U`: a pointer button is released inside the annotation.
    pub mouse_up: Option<AnnotationAction>,
    /// `/Fo`: the annotation receives input focus.
    pub focus: Option<AnnotationAction>,
    /// `/Bl`: the annotation loses input focus.
    pub blur: Option<AnnotationAction>,
}

/// Actions a field's `/AA` dictionary runs when its value is entered, shown or calculated.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct FieldActions {
    /// `/K`: something is entered.
    pub keystroke: Option<FieldScript>,
    /// `/F`: the value is about to be shown.
    pub format: Option<FieldScript>,
    /// `/V`: the value was changed.
    pub validate: Option<FieldScript>,
    /// `/C`: the value of another field was changed.
    pub calculate: Option<FieldScript>,
}

/// An action that applies to the value of a field.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub enum FieldScript {
    /// The bytes of a script that is all the action does.
    Script(Arc<[u8]>),
    /// Anything else.
    Other,
}

/// The entries of a go-to action.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct GoToAction {
    /// The destination.
    pub destination: AnnotationDestination,
}

/// The entries of a remote go-to action.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct GoToRemoteAction {
    /// The file specification.
    pub file_specification: FileSpecification,
    /// The destination.
    pub destination: Option<AnnotationDestination>,
    /// Whether to open in a new window.
    pub new_window: Option<bool>,
}

/// The entries of a URI action.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct UriAction {
    /// The URI bytes.
    pub uri: Arc<[u8]>,
    /// Whether to treat the URI as a map request.
    pub is_map: Option<bool>,
}

/// The entries of a launch action.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct LaunchAction {
    /// The file specification.
    pub file_specification: Option<FileSpecification>,
}

/// The entries of a named action.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct NamedAction {
    /// The action name.
    pub name: Arc<[u8]>,
}

/// The entries of a submit-form action.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct SubmitFormAction {
    /// The file specification.
    pub file_specification: Option<FileSpecification>,
    /// The field names.
    pub fields: Option<Vec<Arc<[u8]>>>,
    /// The submit flags.
    pub flags: Option<i32>,
}

/// The entries of a reset-form action.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct ResetFormAction {
    /// The field names.
    pub fields: Option<Vec<Arc<[u8]>>>,
    /// The reset flags.
    pub flags: Option<i32>,
}

/// The entries of an import-data action.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct ImportDataAction {
    /// The file specification.
    pub file_specification: FileSpecification,
}

/// The entries of a JavaScript action.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct JavaScriptAction {
    /// The script bytes.
    pub script: Arc<[u8]>,
}

/// The entries of a SetOCGState action.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct SetOcgStateAction {
    /// The `/State` operations and their group targets, in source order.
    pub state: OcgState,
    /// Whether to preserve radio-button relationships between groups.
    /// Omission means `true` when the action is executed.
    pub preserve_rb: Option<bool>,
}

/// The entries of a rendition action.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct RenditionAction {
    /// The operation code.
    pub operation: Option<i32>,
}

/// The entries of a transition action.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct TransitionAction {
    /// The duration.
    pub duration: Option<f64>,
}

/// The entries of a hide action.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct HideAction {
    /// The annotations and fields the action applies to.
    pub targets: Vec<HideTarget>,
    /// Whether the targets are hidden; `false` shows them.
    pub hide: bool,
}

/// Owned AnnotationAction data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub enum AnnotationAction {
    /// A go-to action.
    GoTo(GoToAction),
    /// A remote go-to action.
    GoToRemote(GoToRemoteAction),
    /// A URI action.
    Uri(UriAction),
    /// A launch action.
    Launch(LaunchAction),
    /// A named action.
    Named(NamedAction),
    /// A submit-form action.
    SubmitForm(SubmitFormAction),
    /// A reset-form action.
    ResetForm(ResetFormAction),
    /// An import-data action.
    ImportData(ImportDataAction),
    /// A JavaScript action.
    JavaScript(JavaScriptAction),
    /// A SetOCGState action.
    SetOCGState(SetOcgStateAction),
    /// A rendition action.
    Rendition(RenditionAction),
    /// A transition action.
    Trans(TransitionAction),
    /// A GoTo3DView action; the view dictionary is not retained.
    GoTo3DView,
    /// A hide action that hides or shows annotations and the widgets of fields.
    Hide(HideAction),
    /// An action followed by its `/Next` successors, flattened into execution order,
    /// with each action dictionary appearing once.
    Sequence(Vec<AnnotationAction>),
    /// A vendor or future action type.
    Unknown {
        /// The action subtype name.
        action_type: Vec<u8>,
    },
}

impl AnnotationAction {
    /// Trimmed URI of a `Uri` action, or of the first action of a sequence, when it
    /// is an absolute `http`, `https`, or `mailto` target a host may navigate to;
    /// other schemes and actions yield `None`.
    pub fn href(&self) -> Option<String> {
        let uri = match self {
            Self::Uri(action) => &action.uri,
            Self::Sequence(actions) => return actions.first().and_then(Self::href),
            _ => return None,
        };
        let uri = String::from_utf8_lossy(uri).trim().to_owned();
        let lower = uri.to_ascii_lowercase();
        ["http://", "https://", "mailto:"]
            .iter()
            .any(|scheme| lower.starts_with(scheme))
            .then_some(uri)
    }
}

/// Owned InkList data retained from the source PDF.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct InkList {
    /// The parsed stroke lists.
    pub strokes: Vec<Polyline>,
}

/// The distances between the edges of two rectangles, such as `/Rect` and the box drawn in it.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct EdgeInsets {
    /// Distance between the left edges.
    pub left: f32,
    /// Distance between the top edges.
    pub top: f32,
    /// Distance between the right edges.
    pub right: f32,
    /// Distance between the bottom edges.
    pub bottom: f32,
}

/// Owned CaretAnnotation data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct CaretAnnotation {
    /// The `/RD` insets from `/Rect`.
    pub difference_rect: Option<EdgeInsets>,
    /// The caret style.
    pub style: Option<CaretSymbolStyle>,
}

/// The font and color a `/DA` default appearance string selects.
///
/// The string is read as content stream syntax. Only `Tf` and the device fill-color
/// operators `g`, `rg` and `k` are kept; the last valid occurrence of each wins.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct DefaultAppearance {
    /// The font resource name the last `Tf` selects, without its leading slash.
    pub font: Option<Arc<[u8]>>,
    /// The finite font size of the last `Tf`; zero requests automatic sizing.
    pub font_size: Option<f32>,
    /// The fill color of the last valid color operator.
    pub color: Option<Color>,
}

/// Free-text content beyond plain text, which the plain-text editor cannot preserve.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct FreeTextDecoration {
    /// Rich text retained without claiming a rich-text editor or renderer.
    pub rich_contents: Option<Arc<[u8]>>,
    /// The open two- or three-point callout, from its starting point to its attachment
    /// point.
    pub callout: Option<Polyline>,
    /// Retained border effect.
    pub border_effect: Option<BorderEffect>,
}

/// Owned FreeTextAnnotation data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct FreeTextAnnotation {
    /// The font and color the `/DA` default appearance string selects.
    pub default_appearance: Option<DefaultAppearance>,
    /// The text alignment `/Q` selects.
    pub quadding: Option<Alignment>,
    /// The content beyond plain text.
    pub decoration: FreeTextDecoration,
    /// The default style string.
    pub default_style: Option<Arc<[u8]>>,
    /// The `/RD` insets from `/Rect`.
    pub difference_rect: Option<EdgeInsets>,
    /// The intent.
    pub intent: Option<Arc<[u8]>>,
}

/// Owned highlight, underline, squiggly, or strikeout data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct TextMarkupAnnotation {
    /// The quadrilaterals in perimeter order.
    pub quad_points: Vec<Quad>,
}

/// Owned InkAnnotation data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct InkAnnotation {
    /// The ink list; empty when `/InkList` is absent.
    pub ink_list: InkList,
    /// The border style.
    pub border_style: Option<BorderStyle>,
    /// The interior color.
    pub interior_color: Option<Color>,
}

/// The vertices and endpoint decorations of a line, polyline, or polygon.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct PathGeometry {
    /// Ordered vertices; `closed` is true only for polygons and never duplicates a vertex.
    pub vertices: Polyline,
    /// Optional endpoint decorations, preserving unknown names.
    pub endings: Option<[LineEndingStyle; 2]>,
}

/// Owned LineAnnotation data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct LineAnnotation {
    /// The open path between the two required endpoints.
    pub path: PathGeometry,
    /// The border style.
    pub border_style: Option<BorderStyle>,
    /// The interior color.
    pub interior_color: Option<Color>,
    /// The leader line length.
    pub leader_line_length: Option<f32>,
    /// The leader line extension length.
    pub leader_line_extension: Option<f32>,
    /// Whether the caption is positioned at the line's end.
    pub caption: Option<bool>,
    /// The intent.
    pub intent: Option<Arc<[u8]>>,
}

/// Where a link responds to the pointer, how it shows that, and what it opens.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct LinkInteraction {
    /// Optional quadrilateral interaction regions in perimeter order.
    pub quads: Option<Vec<Quad>>,
    /// Pointer highlight feedback metadata.
    pub highlight_mode: Option<LinkHighlightMode>,
    /// Destination used when no action is present.
    pub destination: Option<AnnotationDestination>,
    /// Action metadata taking precedence over the destination.
    pub action: Option<AnnotationAction>,
}

/// Owned LinkAnnotation data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct LinkAnnotation {
    /// Where the link responds and what it opens.
    pub interaction: LinkInteraction,
    /// The border style.
    pub border_style: Option<BorderStyle>,
    /// The border effect.
    pub border_effect: Option<BorderEffect>,
}

/// Owned polygon or polyline data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct PolyPathAnnotation {
    /// The required path; closed for a polygon, open for a polyline.
    pub path: PathGeometry,
    /// The interior color.
    pub interior_color: Option<Color>,
    /// The border style.
    pub border_style: Option<BorderStyle>,
    /// The intent.
    pub intent: Option<Arc<[u8]>>,
}

/// Owned PopupAnnotation data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct PopupAnnotation {
    /// The required parent annotation reference.
    pub parent: Option<u32>,
    /// Whether the popup is open.
    pub open: Option<bool>,
}

/// Owned square or circle data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct SquareCircleAnnotation {
    /// The border style.
    pub border_style: Option<BorderStyle>,
    /// The interior color.
    pub interior_color: Option<Color>,
    /// The border effect.
    pub border_effect: Option<BorderEffect>,
    /// The `/RD` insets from `/Rect`.
    pub difference_rect: Option<EdgeInsets>,
}

/// Owned StampAnnotation data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct StampAnnotation {
    /// The stamp name.
    pub name: Option<Arc<[u8]>>,
}

/// Owned TextAnnotation data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct TextAnnotation {
    /// Whether the note popup starts open.
    pub open: Option<bool>,
    /// The note icon name.
    pub name: Option<Arc<[u8]>>,
    /// The annotation state.
    pub state: Option<Arc<[u8]>>,
    /// The annotation state model.
    pub state_model: Option<Arc<[u8]>>,
    /// The intent name.
    pub intent: Option<Arc<[u8]>>,
}

/// Owned WidgetChoiceOption data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct WidgetChoiceOption {
    /// Value written to the field when this option is selected.
    pub export_value: Arc<[u8]>,
    /// Value presented to the user for this option.
    pub display_value: Arc<[u8]>,
}

/// Owned WidgetFieldValue data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub enum WidgetFieldValue {
    /// A string-like value represented as raw PDF bytes.
    Bytes(Arc<[u8]>),
    /// A dictionary value, such as a signature field value; contents are not retained.
    Dictionary,
    /// An array of widget field values.
    Array(Vec<WidgetFieldValue>),
    /// An explicit PDF null value.
    Null,
}

/// Owned WidgetAnnotation data retained from the source PDF.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct WidgetAnnotation {
    /// Indirect object number of the terminal field that owns this widget.
    ///
    /// Widgets belonging to the same logical field share this identifier even
    /// when other field properties are inherited from higher ancestors.
    pub field_id: Option<u32>,
    /// The form field type.
    pub field_type: Option<Arc<[u8]>>,
    /// The field name.
    pub field_name: Option<Arc<[u8]>>,
    /// The partial `/T` names along the `/Parent` chain, outermost first; joined by
    /// periods they form the fully qualified field name. Defaulted on load so older
    /// sidecars still deserialize.
    #[serde(default)]
    pub partial_names: Vec<Arc<[u8]>>,
    /// The alternate field name.
    pub alternate_name: Option<Arc<[u8]>>,
    /// The mapping name.
    pub mapping_name: Option<Arc<[u8]>>,
    /// The field flags.
    #[cfg_attr(feature = "typescript", ts(type = "number | null"))]
    pub field_flags: Option<WidgetFieldFlags>,
    /// The value.
    pub value: Option<WidgetFieldValue>,
    /// The default value.
    pub default_value: Option<WidgetFieldValue>,
    /// The font and color the `/DA` default appearance string selects.
    pub default_appearance: Option<DefaultAppearance>,
    /// The text alignment `/Q` selects.
    pub quadding: Option<Alignment>,
    /// Maximum number of text characters.
    pub max_length: Option<u32>,
    /// Options available to a choice field.
    pub options: Option<Vec<WidgetChoiceOption>>,
    /// Explicitly selected choice option indices from `/I`.
    pub selected_indices: Option<Vec<u32>>,
    /// Index of the first visible listbox option from `/TI`.
    pub top_index: Option<u32>,
    /// The appearance characteristics.
    pub appearance_characteristics: Option<AppearanceCharacteristics>,
    /// The border style.
    pub border_style: Option<BorderStyle>,
    /// The action dictionary.
    pub action: Option<AnnotationAction>,
    /// The `/AA` pointer and focus trigger actions. Defaulted on load so older
    /// sidecars still deserialize.
    #[serde(default)]
    #[cfg_attr(feature = "typescript", ts(optional))]
    pub additional_actions: Option<WidgetAdditionalActions>,
    /// The `/AA` actions of the field, which apply to its value. Defaulted on load so older
    /// sidecars still deserialize.
    #[serde(default)]
    #[cfg_attr(feature = "typescript", ts(optional))]
    pub field_actions: Option<FieldActions>,
}

/// Native PDF annotation subtype data.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub enum NativeAnnotation {
    /// A text annotation.
    Text(Box<TextAnnotation>),
    /// A link annotation.
    Link(Box<LinkAnnotation>),
    /// A free text annotation.
    FreeText(Box<FreeTextAnnotation>),
    /// A line annotation.
    Line(Box<LineAnnotation>),
    /// A square annotation.
    Square(Box<SquareCircleAnnotation>),
    /// A circle annotation.
    Circle(Box<SquareCircleAnnotation>),
    /// A polygon annotation.
    Polygon(Box<PolyPathAnnotation>),
    /// A polyline annotation.
    PolyLine(Box<PolyPathAnnotation>),
    /// A highlight annotation.
    Highlight(Box<TextMarkupAnnotation>),
    /// An underline annotation.
    Underline(Box<TextMarkupAnnotation>),
    /// A squiggly annotation.
    Squiggly(Box<TextMarkupAnnotation>),
    /// A strikeout annotation.
    StrikeOut(Box<TextMarkupAnnotation>),
    /// A stamp annotation.
    Stamp(Box<StampAnnotation>),
    /// A caret annotation.
    Caret(Box<CaretAnnotation>),
    /// An ink annotation.
    Ink(Box<InkAnnotation>),
    /// A popup annotation.
    Popup(Box<PopupAnnotation>),
    /// A widget annotation.
    Widget(Box<WidgetAnnotation>),
    /// A vendor or future annotation subtype not covered by PDF 1.7 base types.
    Unknown {
        /// Unrecognized PDF subtype bytes.
        subtype: Vec<u8>,
    },
}

/// The readable annotations of a page's `/Annots` array.
pub struct PageAnnotations(pub Vec<SourceAnnotation>);

/// Native PDF annotation data retained from a page object.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
pub struct SourceAnnotation {
    /// Original indirect object number, used to resolve annotation relationships.
    pub object_number: Option<u32>,
    /// Opacity from `/CA` applied by native presentation; opaque when absent.
    #[cfg_attr(feature = "typescript", ts(type = "number"))]
    pub opacity: AlphaConstant,
    /// The annotation subtype name.
    pub subtype: Arc<[u8]>,
    /// The optional annotation rectangle from `/Rect`, in PDF page user space
    /// where `top` is the lower `y` edge. Edges keep their source values and
    /// order, so inverted rectangles are preserved rather than normalized.
    pub rect: Option<Rect>,
    /// The optional annotation contents.
    pub contents: Option<Arc<[u8]>>,
    /// The optional annotation name from `/NM`.
    pub name: Option<Arc<[u8]>>,
    /// The optional annotation flags from `/F`.
    #[cfg_attr(feature = "typescript", ts(type = "number | null"))]
    pub flags: Option<AnnotationFlags>,
    /// The optional appearance dictionary from `/AP`. Not serialized.
    #[serde(skip)]
    #[cfg_attr(feature = "typescript", ts(skip))]
    pub appearance: Option<AppearanceDictionary>,
    /// The optional appearance state from `/AS`.
    pub appearance_state: Option<Arc<[u8]>>,
    /// The optional border array from `/Border`.
    pub border: Option<AnnotationBorder>,
    /// The optional annotation color from `/C`, converted from the source
    /// device color space to sRGB. An empty `/C` array is retained as a fully
    /// transparent color (alpha `0.0`), distinct from an absent entry.
    pub color: Option<Color>,
    /// The optional structure parent index from `/StructParent`.
    pub struct_parent: Option<u32>,
    /// The optional `/OC` optional content membership governing display.
    /// Defaulted on load so sidecars written before this entry still deserialize.
    #[serde(default)]
    #[cfg_attr(feature = "typescript", ts(optional))]
    pub optional_content: Option<OptionalContentMembership>,
    /// The parsed subtype-specific payload.
    pub kind: NativeAnnotation,
}
