//! The style a retained source record presents, resolved when it is adopted.
use crate::error::SourceAdoptionError;
use crate::pdf_data::{AnnotationBorder, BorderStyle, NativeAnnotation, SourceAnnotation};
use crate::style::{Alignment, ResolvedStyle};
use crate::validate::Validate;
use pdf_graphics::color::Color;

/// Border width of a widget with neither `/BS` nor `/Border`: the default `/Border [0 0 1]`.
const WIDGET_DEFAULT_BORDER_WIDTH: f32 = 1.0;

/// The width and dash of the border a source record strokes.
struct SourceBorder {
    /// Nonnegative width in page units.
    width: f32,
    /// Dash lengths; `None` is solid.
    dash: Option<Vec<f32>>,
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
            dash: border
                .dash_pattern
                .as_ref()
                .map(|pattern| pattern.intervals.clone()),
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

    /// The font size that fits a widget's text inside its `/Rect` less `border_width` on
    /// each side; `None` for other records and when nothing fits.
    fn auto_font_size(&self, border_width: f32) -> Option<f32> {
        self.widget()?
            .auto_font_size(&self.bounds().ok()?, border_width)
    }
}

impl ResolvedStyle {
    /// The style `annotation` presents, resolved from its retained source entries.
    ///
    /// `/DA` colors the text, else `/C`; a highlight without either is yellow. The
    /// subtype's `/BS` takes precedence over the common `/Border`. A widget's `/MK` colors
    /// its background and border; other records fill with `/IC` and outline in `/C`. `/DA`
    /// selects the font, auto-sized for single-line widgets, and `/Q` the alignment; push
    /// buttons center their captions regardless of `/Q`, as viewers do.
    ///
    /// This inspects the source only: callers must not overwrite edited Core styles with it.
    ///
    /// # Errors
    /// Returns `Validation` when the resolved style is unusable. Does not panic.
    pub fn from_source(annotation: &SourceAnnotation) -> Result<Self, SourceAdoptionError> {
        let defaults = Self::default();
        let kind = &annotation.kind;
        let widget = annotation.widget();
        let characteristics = widget.and_then(|widget| widget.appearance_characteristics.as_ref());
        let appearance = kind.default_appearance();
        let border = annotation.stroked_border();
        let highlight = matches!(kind, NativeAnnotation::Highlight(_));
        let style = Self {
            color: appearance
                .and_then(|appearance| appearance.color)
                .or(annotation.color)
                .or_else(|| highlight.then(|| Color::from_rgb(1.0, 1.0, 0.0)))
                .unwrap_or(defaults.color),
            background: match characteristics {
                Some(mk) => mk.background_color,
                None => kind.interior_color(),
            },
            border_color: match characteristics {
                Some(mk) => mk.border_color,
                None => annotation.color,
            },
            border_width: border.width,
            opacity: annotation.opacity,
            font_size: appearance
                .and_then(|appearance| {
                    appearance.fixed_font_size().or_else(|| {
                        appearance
                            .requests_auto_size()
                            .then(|| annotation.auto_font_size(border.width))
                            .flatten()
                    })
                })
                .unwrap_or(defaults.font_size),
            font_family: appearance
                .map(|appearance| appearance.generic_font_family().into())
                .unwrap_or(defaults.font_family),
            alignment: if widget.is_some_and(|widget| widget.is_button() && widget.is_push_button())
            {
                Alignment::Center
            } else {
                kind.quadding().unwrap_or_default()
            },
            dash: border.dash,
        };
        style.validate()?;
        Ok(style)
    }
}
