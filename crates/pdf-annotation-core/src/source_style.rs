//! The style a retained source record presents, resolved when it is adopted, and the borders
//! that present a style again.
use crate::error::SourceAdoptionError;
use crate::pdf_data::{
    AnnotationBorder, BorderStyle, BorderStyleName, DefaultAppearance, NativeAnnotation,
    SourceAnnotation, WidgetAnnotation,
};
use crate::source_default_appearance::FontSizeRequest;
use crate::style::{Alignment, ResolvedStyle};
use crate::validate::Validate;
use pdf_graphics::{DashPattern, color::Color};

/// Border width of a widget with neither `/BS` nor `/Border`: the default `/Border [0 0 1]`.
const WIDGET_DEFAULT_BORDER_WIDTH: f32 = 1.0;

/// Color of a highlight with neither `/DA` nor `/C`: yellow.
const HIGHLIGHT_DEFAULT_COLOR: Color = Color::from_rgb(1.0, 1.0, 0.0);

/// The colors of the box a source record presents; `None` where it selects none.
struct BoxColors {
    /// Interior fill.
    background: Option<Color>,
    /// Border outline.
    border: Option<Color>,
}

/// The width and dash of the border a source record strokes.
struct SourceBorder {
    /// Nonnegative width in page units.
    width: f32,
    /// Dash pattern; `None` is solid.
    dash: Option<DashPattern>,
}

impl From<&BorderStyle> for SourceBorder {
    fn from(style: &BorderStyle) -> Self {
        Self {
            width: style.resolved_width(),
            dash: style.resolved_dash(),
        }
    }
}

impl From<&AnnotationBorder> for SourceBorder {
    fn from(border: &AnnotationBorder) -> Self {
        Self {
            width: border.width.max(0.0),
            dash: border.dash_pattern.clone(),
        }
    }
}

impl From<&ResolvedStyle> for BorderStyle {
    /// The border of a style as a `/BS` dictionary holds it.
    fn from(style: &ResolvedStyle) -> Self {
        let dash_pattern = style.border_dash();
        let name = if dash_pattern.is_some() {
            BorderStyleName::Dashed
        } else {
            BorderStyleName::Solid
        };
        Self {
            width: Some(style.border_width),
            style: Some(name),
            dash_pattern,
        }
    }
}

impl From<&ResolvedStyle> for AnnotationBorder {
    /// The border of a style, with square corners, as a `/Border` array holds it.
    fn from(style: &ResolvedStyle) -> Self {
        Self {
            horizontal_radius: 0.0,
            vertical_radius: 0.0,
            width: style.border_width,
            dash_pattern: style.border_dash(),
        }
    }
}

impl SourceAnnotation {
    /// The border this record strokes: the subtype's `/BS`, else the common `/Border`,
    /// else a widget's default border; other records stroke none.
    fn stroked_border(&self) -> SourceBorder {
        if let Some(style) = self.kind.border_style() {
            return style.into();
        }
        if let Some(border) = &self.border {
            return border.into();
        }
        let width = if self.widget().is_some() {
            WIDGET_DEFAULT_BORDER_WIDTH
        } else {
            0.0
        };
        SourceBorder { width, dash: None }
    }

    /// The text or stroke color: the one `appearance` selects, else `/C`, else the
    /// subtype's default. The `/C` of free text is its background instead.
    fn text_color(&self, appearance: Option<&DefaultAppearance>) -> Option<Color> {
        let selected = appearance.and_then(|appearance| appearance.color);
        if matches!(self.kind, NativeAnnotation::FreeText(_)) {
            return selected;
        }
        selected
            .or(self.color)
            .or_else(|| self.kind.default_color())
    }

    /// The background and border colors: a widget's `/MK`, else `/IC` and `/C`. Free text
    /// is filled with `/C` and outlined in `text_color`.
    fn box_colors(&self, text_color: Color) -> BoxColors {
        if matches!(self.kind, NativeAnnotation::FreeText(_)) {
            return BoxColors {
                background: self.color.filter(|color| *color != Color::TRANSPARENT),
                border: Some(text_color),
            };
        }
        let characteristics = self
            .widget()
            .and_then(|widget| widget.appearance_characteristics.as_ref());
        match characteristics {
            Some(characteristics) => BoxColors {
                background: characteristics.background_color,
                border: characteristics.border_color,
            },
            None => BoxColors {
                background: self.kind.interior_color(),
                border: self.color,
            },
        }
    }

    /// The font size `appearance` selects. An automatic size fits a widget's text inside its
    /// `/Rect` less `border_width` on each side; `None` when absent or nothing fits.
    fn font_size(&self, appearance: &DefaultAppearance, border_width: f32) -> Option<f32> {
        match appearance.size_request()? {
            FontSizeRequest::Fixed(size) => Some(size),
            FontSizeRequest::Auto => self
                .widget()?
                .auto_font_size(&self.bounds().ok()?, border_width),
        }
    }

    /// The `/Q` text alignment; push buttons center their captions regardless.
    fn alignment(&self) -> Alignment {
        if self.widget().is_some_and(WidgetAnnotation::is_push_button) {
            return Alignment::Center;
        }
        self.kind.quadding().unwrap_or_default()
    }
}

impl NativeAnnotation {
    /// The color of a subtype that has its own when neither `/DA` nor `/C` selects one.
    const fn default_color(&self) -> Option<Color> {
        match self {
            Self::Highlight(_) => Some(HIGHLIGHT_DEFAULT_COLOR),
            _ => None,
        }
    }
}

impl ResolvedStyle {
    /// The dash lengths of the border as they are; `None` when it is solid.
    fn border_dash(&self) -> Option<DashPattern> {
        let intervals = self.dash.clone().filter(|dash| !dash.is_empty())?;
        Some(DashPattern {
            intervals,
            phase: 0.0,
        })
    }

    /// The style `annotation` presents, resolved from its retained source entries.
    ///
    /// `/DA` colors the text, else `/C`; a highlight without either is yellow. The
    /// subtype's `/BS` takes precedence over the common `/Border`. A widget's `/MK` colors
    /// its background and border; free text fills with `/C` and outlines in its text color;
    /// other records fill with `/IC` and outline in `/C`. `/DA`
    /// selects the font, auto-sized for single-line widgets, and `/Q` the alignment; push
    /// buttons center their captions regardless of `/Q`, as viewers do.
    ///
    /// This inspects the source only: callers must not overwrite edited Core styles with it.
    ///
    /// # Errors
    /// Returns `Validation` when the resolved style is unusable. Does not panic.
    pub fn from_source(annotation: &SourceAnnotation) -> Result<Self, SourceAdoptionError> {
        let defaults = Self::default();
        let appearance = annotation.kind.default_appearance();
        let color = annotation.text_color(appearance).unwrap_or(defaults.color);
        let colors = annotation.box_colors(color);
        let border = annotation.stroked_border();
        let style = Self {
            color,
            background: colors.background,
            border_color: colors.border,
            border_width: border.width,
            opacity: annotation.opacity.value(),
            font_size: appearance
                .and_then(|appearance| annotation.font_size(appearance, border.width))
                .unwrap_or(defaults.font_size),
            font_family: appearance
                .map(|appearance| appearance.generic_font_family().into())
                .unwrap_or(defaults.font_family),
            alignment: annotation.alignment(),
            dash: border.dash.map(|pattern| pattern.intervals),
        };
        style.validate()?;
        Ok(style)
    }
}
