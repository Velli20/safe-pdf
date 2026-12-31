//! Interpretation of retained source metadata, without mutation or parser access.
use crate::error::SourceAdoptionError;
use crate::fields::TextMode;
use crate::pdf_data::*;
use crate::style::Alignment;
use crate::widgets::OFF_STATE;
use num_traits::ToPrimitive;
use pdf_graphics::{DashPattern, color::Color, rect::Rect};

/// Line height, in ems, an auto-sized single-line widget must fit within its height.
const AUTO_SIZE_LINE_FACTOR: f32 = 1.35;

/// Dash and gap length of a dashed `/BS` border without `/D`.
const DEFAULT_BORDER_DASH: f32 = 3.0;

/// Estimated average glyph advance, in ems, used to fit a push-button caption's width.
const AVERAGE_GLYPH_EM: f32 = 0.6;

/// Decode an optional PDF text string; absence yields an empty string.
///
/// Returns `InvalidTextString` for bytes without a Unicode interpretation.
pub(crate) fn decode_text(bytes: Option<&[u8]>) -> Result<String, SourceAdoptionError> {
    Ok(pdf_object_reader::text_string::decode(
        bytes.unwrap_or_default(),
    )?)
}

impl BorderStyle {
    /// Resolve retained `/W`: absent means one page unit and negative means zero.
    /// Does not mutate metadata or panic.
    pub fn resolved_width(&self) -> f32 {
        self.width.unwrap_or(1.0).max(0.0)
    }

    /// Resolve the dash pattern the border strokes with: `/D` only for the Dashed style,
    /// defaulting to `[3]`; every other style is solid (`None`).
    pub fn resolved_dash(&self) -> Option<DashPattern> {
        matches!(self.style, Some(BorderStyleName::Dashed)).then(|| {
            self.dash_pattern.clone().unwrap_or_else(|| DashPattern {
                intervals: vec![DEFAULT_BORDER_DASH; 2],
                phase: 0.0,
            })
        })
    }

    /// Whether the border is beveled or inset, which draws it twice as deep inside the
    /// annotation rectangle.
    pub fn is_three_dimensional(&self) -> bool {
        matches!(
            self.style,
            Some(BorderStyleName::Beveled | BorderStyleName::Inset)
        )
    }
}

impl SourceAnnotation {
    /// The widget record, when this is a widget annotation.
    pub(crate) fn widget(&self) -> Option<&WidgetAnnotation> {
        match &self.kind {
            NativeAnnotation::Widget(widget) => Some(widget),
            _ => None,
        }
    }

    /// Decode the retained `/Contents`; absent contents yield an empty string.
    pub fn contents(&self) -> Result<String, SourceAdoptionError> {
        decode_text(self.contents.as_deref())
    }

    /// Normalize the rectangle the record is drawn in into validated bounds, whatever its
    /// edge order: `/Rect`, or the note icon's square for a note drawn with it.
    ///
    /// Returns `MissingRect` when the record has no rectangle and `InvalidRect`
    /// when the normalized rectangle is nonfinite or empty. Does not panic.
    pub fn bounds(&self) -> Result<Rect, SourceAdoptionError> {
        let rect = self
            .drawn_rect()
            .ok_or(SourceAdoptionError::MissingRect)?
            .normalized();
        if !rect.is_valid() {
            return Err(SourceAdoptionError::InvalidRect);
        }
        Ok(rect)
    }

    /// Borrow the retained action of a link or widget; other subtypes carry none.
    pub fn action(&self) -> Option<&AnnotationAction> {
        match &self.kind {
            NativeAnnotation::Link(v) => v.interaction.action.as_ref(),
            NativeAnnotation::Widget(v) => v.action.as_ref(),
            _ => None,
        }
    }

    /// The rectangle that places the live annotation, or `None` when its own geometry does:
    /// always for text markup, and for ink whose rectangle is unusable. Unknown subtypes
    /// may lack a rectangle.
    ///
    /// # Errors
    /// Propagates [`Self::bounds`] errors for every other record, including ink without
    /// strokes and unknown subtypes with an unusable rectangle.
    pub(crate) fn placement(&self) -> Result<Option<Rect>, SourceAdoptionError> {
        match &self.kind {
            NativeAnnotation::Highlight(_)
            | NativeAnnotation::Underline(_)
            | NativeAnnotation::Squiggly(_)
            | NativeAnnotation::StrikeOut(_) => Ok(None),
            NativeAnnotation::Ink(v) if !v.ink_list.strokes.is_empty() => Ok(self.bounds().ok()),
            NativeAnnotation::Unknown { .. } if self.rect.is_none() => Ok(None),
            _ => self.bounds().map(Some),
        }
    }

    /// Resolve the source button's on-state without changing the live shared field.
    ///
    /// Prefer a current non-Off `/AS` present in normal appearance names; otherwise
    /// use the first non-Off name. Checkboxes without one use `Yes`. The caller must
    /// supply a button annotation. Returns `MissingButtonOnState` when no state can
    /// be resolved. This method borrows source bytes and does not panic.
    pub fn button_on_state(&self) -> Result<&[u8], SourceAdoptionError> {
        let states = match self.appearance.as_ref().and_then(|ap| ap.normal.as_ref()) {
            Some(AppearanceStreams::States(states)) => states.as_slice(),
            _ => &[],
        };
        if let Some(state) = self.appearance_state.as_deref().filter(|state| {
            *state != OFF_STATE && states.iter().any(|candidate| *candidate.name == **state)
        }) {
            return Ok(state);
        }
        if let Some(name) = states
            .iter()
            .map(|candidate| candidate.name.as_bytes())
            .find(|name| *name != OFF_STATE)
        {
            return Ok(name);
        }
        if matches!(&self.kind, NativeAnnotation::Widget(widget) if widget.is_checkbox()) {
            return Ok(b"Yes");
        }
        Err(SourceAdoptionError::MissingButtonOnState)
    }
}

impl FreeTextDecoration {
    /// Whether there is none, so a plain-text edit preserves the annotation's semantics.
    /// Annotation flags are checked separately.
    pub fn is_plain(&self) -> bool {
        *self == Self::default()
    }
}

impl LinkInteraction {
    /// The action, or the destination as a go-to action when no action is present.
    pub fn resolved_action(&self) -> Option<AnnotationAction> {
        self.action.clone().or_else(|| {
            self.destination
                .clone()
                .map(|destination| AnnotationAction::GoTo(GoToAction { destination }))
        })
    }
}

impl WidgetAnnotation {
    /// Whether retained `/FT` is `Btn`. Does not inspect flags or panic.
    pub fn is_button(&self) -> bool {
        self.field_type.as_deref() == Some(b"Btn")
    }

    /// Whether retained type and flags describe a checkbox. Does not panic.
    pub fn is_checkbox(&self) -> bool {
        self.is_button() && !self.is_radio_button() && !self.is_push_button()
    }

    /// Whether retained `/FT` and flags describe a listbox. Does not panic.
    pub fn is_listbox(&self) -> bool {
        self.field_type.as_deref() == Some(b"Ch") && !self.is_combo_box()
    }

    /// Whether `/FT` and flags describe a checkbox or radio button.
    pub fn is_toggle_button(&self) -> bool {
        self.is_button() && !self.is_push_button()
    }

    /// Text entry mode from the retained flags; password takes precedence over multiline.
    pub fn text_mode(&self) -> TextMode {
        if self.has_flag(WidgetFieldFlags::PASSWORD) {
            TextMode::Password
        } else if self.has_flag(WidgetFieldFlags::MULTILINE) {
            TextMode::Multiline
        } else {
            TextMode::SingleLine
        }
    }

    /// Whether the retained `/Ff` entry sets `flag`.
    ///
    /// This reads the bit alone, as do the flag queries below, and bit meanings depend
    /// on the field type, so callers check `/FT` separately.
    fn has_flag(&self, flag: WidgetFieldFlags) -> bool {
        self.field_flags.unwrap_or_default().contains(flag)
    }

    /// Whether the comb flag is set.
    pub fn is_comb(&self) -> bool {
        self.has_flag(WidgetFieldFlags::COMB)
    }

    /// The number of cells of a comb text field: the positive `/MaxLen` of a single-line one
    /// with the comb flag. `None` for other text fields.
    pub fn comb_cells(&self) -> Option<u32> {
        if !self.is_comb() || self.text_mode() != TextMode::SingleLine {
            return None;
        }
        self.max_length.filter(|cells| *cells > 0)
    }

    /// Whether the radio flag is set.
    pub fn is_radio_button(&self) -> bool {
        self.has_flag(WidgetFieldFlags::RADIO_BUTTON)
    }

    /// Whether retained `/FT` and flags describe a push button.
    pub fn is_push_button(&self) -> bool {
        self.is_button() && self.has_flag(WidgetFieldFlags::PUSH_BUTTON)
    }

    /// Whether the combo flag is set.
    pub fn is_combo_box(&self) -> bool {
        self.has_flag(WidgetFieldFlags::COMBO_BOX)
    }

    /// Whether the combo edit flag is set.
    pub fn is_editable(&self) -> bool {
        self.has_flag(WidgetFieldFlags::EDIT)
    }

    /// Whether the multiple selection flag is set.
    pub fn is_multi_select(&self) -> bool {
        self.has_flag(WidgetFieldFlags::MULTI_SELECT)
    }

    /// Whether the read-only flag is set.
    pub fn is_read_only(&self) -> bool {
        self.has_flag(WidgetFieldFlags::READ_ONLY)
    }

    /// Whether the required flag is set.
    pub fn is_required(&self) -> bool {
        self.has_flag(WidgetFieldFlags::REQUIRED)
    }

    /// Whether the no-toggle-to-off flag is set.
    pub fn is_no_toggle_to_off(&self) -> bool {
        self.has_flag(WidgetFieldFlags::NO_TOGGLE_TO_OFF)
    }

    /// Whether the radios-in-unison flag is set.
    pub fn is_radios_in_unison(&self) -> bool {
        self.has_flag(WidgetFieldFlags::RADIOS_IN_UNISON)
    }

    /// Counterclockwise content rotation in degrees from `/MK /R`; zero when absent.
    pub fn rotation(&self) -> i32 {
        self.appearance_characteristics
            .as_ref()
            .and_then(|characteristics| characteristics.rotation)
            .unwrap_or(0)
    }

    /// Resolve source choice indices, preferring explicit `/I` over inferred `/V`.
    ///
    /// Inferred values use the first matching export value, then sort and deduplicate
    /// the indices. Core value commands intentionally require
    /// ordered distinct option identities instead. Returns `IndexOverflow` if a
    /// platform index cannot fit u32; does not mutate state or panic.
    pub fn selected_option_indices(&self) -> Result<Vec<u32>, SourceAdoptionError> {
        if let Some(indices) = &self.selected_indices {
            return Ok(indices.clone());
        }
        let Some(options) = &self.options else {
            return Ok(Vec::new());
        };
        let values: &[WidgetFieldValue] = match &self.value {
            Some(WidgetFieldValue::Array(values)) => values,
            Some(value) => std::slice::from_ref(value),
            None => &[],
        };
        let mut indices = Vec::new();
        for value in values {
            if let WidgetFieldValue::Bytes(value) = value
                && let Some(index) = options
                    .iter()
                    .position(|option| option.export_value == *value)
            {
                indices.push(u32::try_from(index).map_err(|_| {
                    SourceAdoptionError::IndexOverflow {
                        field: "choice index",
                    }
                })?);
            }
        }
        indices.sort_unstable();
        indices.dedup();
        Ok(indices)
    }

    /// Font size for a `/DA` auto size (`0 Tf`) that fits the text inside `rect` less
    /// `border_width` on each side, or `None` to keep the default size.
    ///
    /// Only single-line text, combo boxes, and push buttons are auto-sized; a push
    /// button's `/MK /CA` caption must also fit the width. Returns `None` when the
    /// border leaves no room. Does not panic.
    pub fn auto_font_size(&self, rect: &Rect, border_width: f32) -> Option<f32> {
        let single_line = match self.field_type.as_deref() {
            Some(b"Tx") => self.text_mode() != TextMode::Multiline,
            Some(b"Ch") => self.is_combo_box(),
            Some(b"Btn") => self.is_push_button(),
            _ => false,
        };
        if !single_line {
            return None;
        }
        let inset = border_width * 2.0;
        let line_fit = (rect.height() - inset) / AUTO_SIZE_LINE_FACTOR;
        let caption_chars = self
            .is_push_button()
            .then_some(self.appearance_characteristics.as_ref())
            .flatten()
            .and_then(|mk| mk.normal_caption.as_deref())
            .and_then(|caption| pdf_object_reader::text_string::decode(caption).ok())
            .map(|caption| caption.chars().count())
            .and_then(|count| count.to_f32())
            .filter(|count| *count > 0.0);
        let size = caption_chars.map_or(line_fit, |count| {
            line_fit.min((rect.width() - inset) / (AVERAGE_GLYPH_EM * count))
        });
        (size.is_finite() && size > 0.0).then_some(size)
    }
}

impl NativeAnnotation {
    /// The `/BS` that styles the outline of a shape, line, polygon, polyline, ink, or
    /// widget. A link's `/BS` is retained in its record but does not style it.
    pub(crate) fn border_style(&self) -> Option<&BorderStyle> {
        match self {
            Self::Square(v) | Self::Circle(v) => v.border_style.as_ref(),
            Self::Line(v) => v.border_style.as_ref(),
            Self::Polygon(v) | Self::PolyLine(v) => v.border_style.as_ref(),
            Self::Ink(v) => v.border_style.as_ref(),
            Self::Widget(v) => v.border_style.as_ref(),
            _ => None,
        }
    }

    /// The `/IC` interior color of a shape, line, polygon, polyline, or ink.
    pub(crate) fn interior_color(&self) -> Option<Color> {
        match self {
            Self::Square(v) | Self::Circle(v) => v.interior_color,
            Self::Line(v) => v.interior_color,
            Self::Polygon(v) | Self::PolyLine(v) => v.interior_color,
            Self::Ink(v) => v.interior_color,
            _ => None,
        }
    }

    /// The `/DA` of a widget or free text, the subtypes that lay out variable text.
    pub(crate) fn default_appearance(&self) -> Option<&DefaultAppearance> {
        match self {
            Self::Widget(v) => v.default_appearance.as_ref(),
            Self::FreeText(v) => v.default_appearance.as_ref(),
            _ => None,
        }
    }

    /// The `/Q` alignment of a widget or free text.
    pub(crate) fn quadding(&self) -> Option<Alignment> {
        match self {
            Self::Widget(v) => v.quadding,
            Self::FreeText(v) => v.quadding,
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn border_dash_applies_only_to_dashed_style() {
        let pattern = |dash: f32| DashPattern {
            intervals: vec![dash, dash],
            phase: 0.0,
        };
        let border = |style| BorderStyle {
            width: Some(6.0),
            style: Some(style),
            dash_pattern: Some(pattern(2.0)),
        };
        assert_eq!(border(BorderStyleName::Solid).resolved_dash(), None);
        assert_eq!(
            border(BorderStyleName::Dashed).resolved_dash(),
            Some(pattern(2.0))
        );
        let dashed_without_pattern = BorderStyle {
            dash_pattern: None,
            ..border(BorderStyleName::Dashed)
        };
        assert_eq!(dashed_without_pattern.resolved_dash(), Some(pattern(3.0)));
    }
}
