//! The live value of a text-entry widget, which the host paints on the page canvas in
//! the widget's `/DA` font in place of the value its source appearance shows.
use crate::{
    comb_cells::CombCells,
    fields::{Field, FieldKind, TextMode},
    models::Annotation,
    pdf_data::BorderStyle,
    style::Alignment,
};
use pdf_graphics::{color::Color, rect::Rect};
use std::sync::Arc;

/// The color of negative numbers in formats that tell them apart by it.
const RED: Color = Color::from_rgb(1.0, 0.0, 0.0);

/// A text-entry widget's live value and the `/DA` text state it is drawn with.
#[derive(Clone, Debug)]
pub struct VariableText {
    /// The text drawn; empty for a password field, whose value is never painted.
    pub value: String,
    /// The font resource name `/DA` selects, without its leading slash.
    pub font: Arc<[u8]>,
    /// Positive font size in page units, already fitted when `/DA` asks for auto size.
    pub font_size: f32,
    /// Text color.
    pub color: Color,
    /// Horizontal alignment from `/Q`.
    pub alignment: Alignment,
    /// Inset, in page units, of the box the value is laid out in from each side of the
    /// appearance box.
    pub inset: f32,
    /// Whether the value wraps onto several lines.
    pub multiline: bool,
    /// The number of equally wide cells a comb field spaces its characters into, one each;
    /// `None` for other fields.
    pub comb: Option<u32>,
}

impl VariableText {
    /// This text with its value left out, for an entry whose control shows the value.
    #[must_use]
    pub fn without_value(self) -> Self {
        Self {
            value: String::new(),
            ..self
        }
    }

    /// The cells of a comb field whose appearance box is `bounds`: they divide the box less
    /// the text inset on each side. `None` for other fields.
    #[must_use]
    pub fn comb_cells(&self, bounds: &Rect) -> Option<CombCells> {
        Some(CombCells {
            count: self.comb?,
            area: bounds.inset(self.inset),
            alignment: self.alignment,
        })
    }
}

impl Annotation {
    /// The live value of this widget, bound to `field`, when the host paints it: an
    /// editable text field or editable combo box with a normal appearance and a `/DA`
    /// font. `None` for other widgets and annotations.
    pub(crate) fn variable_text(&self, field: &Field) -> Option<VariableText> {
        let definition = &field.definition;
        let comb = self.comb_cells(field);
        let (value, multiline) = match &definition.content {
            FieldKind::Text(_) if definition.read_only => return None,
            FieldKind::Text(text) => match text.mode {
                TextMode::Password => (String::new(), false),
                TextMode::Multiline => (text.value.clone(), true),
                TextMode::SingleLine => (text.value.clone(), false),
            },
            FieldKind::ComboBox(combo) if combo.editable => {
                (combo.display_text().to_owned(), false)
            }
            _ => return None,
        };
        let shown = definition.behavior.format.show(&value);
        if !self.has_normal_appearance() {
            return None;
        }
        let font = self
            .source_widget()?
            .default_appearance
            .as_ref()?
            .font
            .clone()?;
        let style = &self.content.style;
        let is_red = shown.as_ref().is_some_and(|shown| shown.is_red);
        Some(VariableText {
            value: shown.map_or(value, |shown| shown.text),
            font,
            font_size: style.font_size,
            color: if is_red { RED } else { style.color },
            alignment: style.alignment,
            inset: self.text_inset(style.border_width),
            multiline,
            comb,
        })
    }

    /// Inset, in page units, of the box a text entry with a `border_width` border lays its
    /// value out in, as viewers lay form text out: the border width, doubled for a beveled
    /// or inset border.
    pub(crate) fn text_inset(&self, border_width: f32) -> f32 {
        let three_dimensional = self
            .source_widget()
            .and_then(|widget| widget.border_style.as_ref())
            .is_some_and(BorderStyle::is_three_dimensional);
        if three_dimensional {
            border_width * 2.0
        } else {
            border_width
        }
    }

    /// The cells of this widget, bound to `field`, when that is a comb text field.
    pub(crate) fn comb_cells(&self, field: &Field) -> Option<u32> {
        let FieldKind::Text(_) = &field.definition.content else {
            return None;
        };
        self.source_widget()?.comb_cells()
    }

    /// Whether `field`, this widget's bound text field or combo box, still holds the source
    /// `/V`, which the widget's source appearance shows as its author formatted it.
    pub(crate) fn shows_source_value(&self, field: &Field) -> bool {
        let Some(widget) = self.source_widget() else {
            return false;
        };
        let definition = &field.definition;
        if widget.behavior(&definition.content).format != definition.behavior.format {
            return false;
        }
        match &definition.content {
            FieldKind::Text(text) => widget.text_value().is_ok_and(|value| value == text.value),
            FieldKind::ComboBox(_) => widget
                .choice_field()
                .is_ok_and(|source| source == field.definition.content),
            _ => false,
        }
    }

    /// Whether `field`, this widget's bound list box, still holds the source selection,
    /// which the widget's source appearance shows.
    pub(crate) fn shows_source_selection(&self, field: &Field) -> bool {
        matches!(field.definition.content, FieldKind::ListBox(_))
            && self
                .source_widget()
                .and_then(|widget| widget.choice_field().ok())
                .is_some_and(|source| source == field.definition.content)
    }
}
