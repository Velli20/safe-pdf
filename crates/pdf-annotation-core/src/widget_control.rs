//! A widget's bound field and the host control and button state derived from it.
use crate::entry::{ControlContent, WidgetControl};
use crate::{
    engine::DocumentView,
    fields::{Field, FieldKind, OptionId},
    kind::AnnotationKind,
    layer_error::{AnnotationLayerError, AnnotationLayerResult},
    models::Annotation,
    pdf_data::WidgetAnnotation,
};

/// The appearance state a widget selects when it is painted on the page canvas.
pub(crate) enum PaintedState {
    /// A push button, or a text field whose value is still its source `/V`, draws its
    /// source `/AS`.
    Source,
    /// A checkbox or radio option draws its on-state when selected, else `/Off`.
    Checked(bool),
}

impl Annotation {
    /// The shared field this widget is bound to; `None` for other kinds.
    ///
    /// # Errors
    /// Returns an error when the bound field is missing from `view`.
    pub(crate) fn widget_field<'a>(
        &self,
        view: &DocumentView<'a>,
    ) -> AnnotationLayerResult<Option<&'a Field>> {
        self.content
            .payload
            .bound_field()
            .map(|id| {
                view.field(id)
                    .ok_or(AnnotationLayerError::InvalidInput("widget field"))
            })
            .transpose()
    }

    /// Builds the control for a widget bound to `field`, or `None` for unsupported fields.
    pub(crate) fn widget_control(&self, field: &Field) -> Option<WidgetControl> {
        let AnnotationKind::Widget(binding) = &self.content.payload else {
            return None;
        };
        let painted_state = self.painted_state(field);
        let text = self.variable_text(field);
        let text_inset = text.as_ref().map_or(0.0, |text| text.inset);
        let checked = matches!(painted_state, Some(PaintedState::Checked(true)));
        Some(WidgetControl {
            field: binding.field(),
            label: field.definition.label.clone(),
            required: field.definition.required,
            rotation: self.source_widget().map_or(0, WidgetAnnotation::rotation),
            painted: text.is_some() || painted_state.is_some() && self.has_normal_appearance(),
            content: self.control_content(field, binding.option(), checked, text_inset)?,
        })
    }

    /// The content of the control for this widget, bound to `field`; `None` for unsupported
    /// fields. A toggle turns `option` on and is on when `checked`; a text entry lays its
    /// value out `text_inset` page units inside the widget.
    fn control_content(
        &self,
        field: &Field,
        option: Option<OptionId>,
        checked: bool,
        text_inset: f32,
    ) -> Option<ControlContent> {
        Some(match &field.definition.content {
            FieldKind::Text(text) => ControlContent::Text {
                field: text.clone(),
                text_inset,
                comb: self.comb_cells(field),
            },
            FieldKind::Checkbox(_) => ControlContent::Checkbox { checked },
            FieldKind::CheckboxGroup(_) => ControlContent::CheckboxGroup { option, checked },
            FieldKind::Radio(_) => ControlContent::Radio { option, checked },
            FieldKind::ListBox(list) => ControlContent::ListBox {
                field: list.clone(),
                top_index: self
                    .source_widget()
                    .and_then(|widget| widget.top_index)
                    .unwrap_or(0),
            },
            FieldKind::ComboBox(combo) => ControlContent::ComboBox {
                field: combo.clone(),
                text_inset,
            },
            FieldKind::Button(button) => ControlContent::Button(button.clone()),
            FieldKind::Unsupported(_) => return None,
        })
    }

    /// How this widget, bound to `field`, selects its appearance state; `None` for
    /// non-widgets and fields whose control presents their value instead: edited text
    /// fields and combo boxes, and changed list box selections. Signature and unknown-type
    /// fields have no control, so their source appearance stays current.
    pub(crate) fn painted_state(&self, field: &Field) -> Option<PaintedState> {
        let AnnotationKind::Widget(binding) = &self.content.payload else {
            return None;
        };
        let option = binding.option();
        let selects = |selected: Option<OptionId>| option.is_some() && selected == option;
        Some(match &field.definition.content {
            FieldKind::Button(_) | FieldKind::Unsupported(_) => PaintedState::Source,
            // The source appearance stays current while the value is still the source `/V`,
            // which a read-only value always is, and shows it formatted as its author did.
            FieldKind::Text(_) | FieldKind::ComboBox(_)
                if field.definition.read_only || self.shows_source_value(field) =>
            {
                PaintedState::Source
            }
            // A list box's source appearance stays current while its selection is still the
            // source one, and draws its options in the `/DA` font.
            FieldKind::ListBox(_)
                if field.definition.read_only || self.shows_source_selection(field) =>
            {
                PaintedState::Source
            }
            FieldKind::Checkbox(checkbox) => PaintedState::Checked(checkbox.checked),
            FieldKind::CheckboxGroup(group) => PaintedState::Checked(selects(group.selected)),
            FieldKind::Radio(radio) => PaintedState::Checked(selects(radio.selected)),
            _ => return None,
        })
    }
}
