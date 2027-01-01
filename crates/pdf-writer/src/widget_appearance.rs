//! Generated appearances of form fields.

use pdf_annotation_core::{
    comb_cells::CombCells,
    field_behavior::FieldFormat,
    field_number::ShownValue,
    fields::{FieldKind, ListBoxField, TextField, TextMode},
    pdf_data::{AppearanceDictionary, AppearanceState, AppearanceStreams, WidgetAnnotation},
    style::{Alignment, ResolvedStyle},
    widgets::OFF_STATE,
};
use pdf_font_embedding::EmbeddedFont;
use pdf_graphics::{
    AlphaConstant, LineStyle, QuarterTurn, color::Color, pdf_path::PdfPath, point::Point,
    polyline::Polyline, rect::Rect, transform::Transform,
};
use pdf_object_reader::pdf_name::PdfName;
use pdf_object_writer::ObjectRef;

use crate::{
    appearance_box::AppearanceBox,
    appearance_frame::{AppearanceFrame, DrawnAppearance},
    appearance_text::{AppearanceText, TextPlacement},
    button_states::ButtonState,
    color::ColorSpec,
    content_canvas::ContentCanvas,
    document_assets::DocumentAssets,
    error::{WriteError, WriteResult},
    path_paint::PathPaint,
};

/// The corners of a check mark in a unit square.
const CHECK_MARK: [Point; 3] = [
    Point { x: 0.2, y: 0.5 },
    Point { x: 0.42, y: 0.25 },
    Point { x: 0.8, y: 0.78 },
];
/// The line width of a check mark relative to its square.
const CHECK_MARK_WIDTH: f32 = 0.12;
/// The space around the dot of a radio button relative to the button.
const RADIO_DOT_INSET: f32 = 0.28;
/// The background of selected list options, the light blue viewers commonly use.
const SELECTION_COLOR: ColorSpec = ColorSpec::Rgb([0.6, 0.757, 0.855]);

/// The color of negative numbers in formats that tell them apart by it.
const RED: Color = Color::from_rgb(1.0, 0.0, 0.0);

/// How a widget arranges its content, beyond what the annotation model says.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct WidgetLayout {
    /// The rotation of the content in the widget, counterclockwise as the widget states it.
    rotation: QuarterTurn,
    /// The number of equally wide cells that hold one character each, if the text is spaced
    /// that way.
    cells: Option<u32>,
}

impl From<&WidgetAnnotation> for WidgetLayout {
    fn from(widget: &WidgetAnnotation) -> Self {
        Self {
            rotation: QuarterTurn::from_degrees(widget.rotation()).unwrap_or_default(),
            cells: widget.comb_cells(),
        }
    }
}

/// The appearance of a widget.
pub(crate) struct WidgetAppearance<'a> {
    /// The field the widget displays, with its value.
    pub(crate) kind: &'a FieldKind,
    /// How the value is shown.
    pub(crate) format: &'a FieldFormat,
    /// The state in which the widget is on, for checkboxes and radio buttons.
    pub(crate) state: Option<&'a ButtonState>,
    /// The widget's style.
    pub(crate) style: &'a ResolvedStyle,
    /// Where the widget is.
    pub(crate) bounds: Rect,
    /// How its content is arranged.
    pub(crate) layout: WidgetLayout,
    /// The font of its text.
    pub(crate) font: Option<ObjectRef<EmbeddedFont>>,
}

impl WidgetAppearance<'_> {
    /// Draws the appearance, for a checkbox or radio button in both of its states.
    ///
    /// # Errors
    /// Fails when there is text but no font to draw it with.
    pub(crate) fn draw(&self, assets: &mut DocumentAssets) -> WriteResult<DrawnAppearance> {
        let frame = AppearanceFrame {
            bounds: self.bounds,
            opacity: AlphaConstant::new(self.style.opacity),
        };
        let Some(state) = self.state else {
            let form = frame.draw(assets, |canvas| {
                self.turn(canvas);
                self.frame().draw(canvas)?;
                self.frame()
                    .draw_inside(canvas, |canvas| self.draw_value(canvas))
            })?;
            return Ok(form.into());
        };
        let off = frame.draw(assets, |canvas| {
            self.turn(canvas);
            self.draw_button(canvas)
        })?;
        let on = frame.draw(assets, |canvas| {
            self.turn(canvas);
            self.draw_button(canvas)?;
            self.draw_mark(canvas);
            Ok(())
        })?;
        let states = vec![
            AppearanceState {
                name: state.name.clone(),
                stream: on,
            },
            AppearanceState {
                name: PdfName::from_bytes(OFF_STATE),
                stream: off,
            },
        ];
        Ok(DrawnAppearance {
            streams: AppearanceDictionary {
                normal: Some(AppearanceStreams::States(states)),
                down: None,
            },
            state: Some(state.current()),
        })
    }

    /// Maps the upright widget that is drawn onto the place of the rotated one.
    fn turn(&self, canvas: &mut ContentCanvas<'_>) {
        if self.layout.rotation == QuarterTurn::None {
            return;
        }
        let placement = Transform::from_quarter_turn(self.layout.rotation, &self.bounds);
        canvas.transform(&placement);
    }

    /// The edges of the widget as it is drawn, before it is turned.
    fn upright_bounds(&self) -> Rect {
        if self.layout.rotation == QuarterTurn::None {
            return self.bounds;
        }
        let size = self.bounds.size().quarter_turned(self.layout.rotation);
        Rect::new(size.width, size.height)
    }

    /// The widget's background and border.
    fn frame(&self) -> AppearanceBox<'_> {
        AppearanceBox {
            bounds: self.upright_bounds(),
            style: self.style,
        }
    }

    /// Whether the widget is a radio button.
    fn is_radio(&self) -> bool {
        matches!(self.kind, FieldKind::Radio(_))
    }

    /// Draws a checkbox or radio button that is off.
    fn draw_button(&self, canvas: &mut ContentCanvas<'_>) -> WriteResult<()> {
        if self.is_radio() {
            self.frame().draw_round(canvas)
        } else {
            self.frame().draw(canvas)
        }
    }

    /// Draws what shows that a checkbox or radio button is on.
    fn draw_mark(&self, canvas: &mut ContentCanvas<'_>) {
        let inside = self.frame().inside();
        let side = inside.width().min(inside.height());
        let left = (inside.left + inside.right - side) / 2.0;
        let bottom = (inside.top + inside.bottom - side) / 2.0;
        if self.is_radio() {
            let square = Rect {
                left,
                top: bottom,
                right: left + side,
                bottom: bottom + side,
            };
            let dot = PathPaint::filled(self.style.color);
            let dot_bounds = square.inset(side * RADIO_DOT_INSET);
            canvas.draw_path(&PdfPath::ellipse(&dot_bounds), &dot);
            return;
        }
        let corners = CHECK_MARK
            .map(|corner| Point::new(left + corner.x * side, bottom + corner.y * side))
            .to_vec();
        let mark = PathPaint::stroked(self.style.color, LineStyle::round(side * CHECK_MARK_WIDTH));
        canvas.draw_path(&Polyline::new(corners, false).to_pdf_path(), &mark);
    }

    /// Draws the value or caption of a field without states.
    fn draw_value(&self, canvas: &mut ContentCanvas<'_>) -> WriteResult<()> {
        match self.kind {
            FieldKind::Text(field) => self.draw_text_field(field, canvas),
            FieldKind::ComboBox(combo) => {
                let shown = self.shown(combo.display_text());
                self.value_line(&shown).draw(canvas)
            }
            FieldKind::Button(button) => self.line(&button.caption, Alignment::Center).draw(canvas),
            FieldKind::ListBox(list) => self.draw_list(list, canvas),
            _ => Ok(()),
        }
    }

    /// Draws the text of a text field. A password shows nothing, since it is not written.
    fn draw_text_field(
        &self,
        field: &TextField,
        canvas: &mut ContentCanvas<'_>,
    ) -> WriteResult<()> {
        let shown = self.shown(&field.value);
        let line = self.value_line(&shown);
        match field.mode {
            TextMode::Password => Ok(()),
            TextMode::SingleLine => match self.layout.cells.and(field.max_length) {
                Some(cells) => self.draw_cells(&shown.text, cells, canvas),
                None => line.draw(canvas),
            },
            TextMode::Multiline => AppearanceText {
                placement: TextPlacement::Wrapped,
                ..line
            }
            .draw(canvas),
        }
    }

    /// Draws each character of `text` in the middle of its cell, of which there are `cells`.
    fn draw_cells(
        &self,
        text: &str,
        cells: u32,
        canvas: &mut ContentCanvas<'_>,
    ) -> WriteResult<()> {
        let cells = CombCells {
            count: cells,
            area: self.frame().inside(),
            alignment: self.style.alignment,
        };
        for cell in cells.place(text) {
            let text = cell.character.to_string();
            let line = self.line(&text, Alignment::Center);
            AppearanceText {
                bounds: Rect {
                    left: cell.bounds.left,
                    right: cell.bounds.right,
                    ..line.bounds
                },
                ..line
            }
            .draw(canvas)?;
        }
        Ok(())
    }

    /// Draws the options that fit, from the first one, with the selected ones highlighted.
    fn draw_list(&self, list: &ListBoxField, canvas: &mut ContentCanvas<'_>) -> WriteResult<()> {
        if list.options.is_empty() {
            return Ok(());
        }
        let font = self.font.ok_or(WriteError::MissingAnnotationFont)?;
        let program = canvas.assets().fonts.get(font)?.program();
        let row_height = program.line_extents(self.style.font_size)?.height();
        let inside = self.frame().inside();
        let text_bounds = self.frame().content_bounds();
        let mut row = Rect {
            top: inside.bottom - row_height,
            ..inside
        };
        for option in &list.options {
            if row.top < inside.top {
                break;
            }
            if list.selection.selected().contains(&option.id) {
                let highlight = PathPaint::filled(SELECTION_COLOR);
                canvas.draw_path(&PdfPath::from(&row), &highlight);
            }
            AppearanceText {
                bounds: Rect {
                    left: text_bounds.left,
                    right: text_bounds.right,
                    ..row
                },
                ..self.line(&option.label, self.style.alignment)
            }
            .draw(canvas)?;
            row.bottom = row.top;
            row.top -= row_height;
        }
        Ok(())
    }

    /// How `value` is shown.
    fn shown(&self, value: &str) -> ShownValue {
        self.format.show(value).unwrap_or_else(|| ShownValue {
            text: value.to_owned(),
            is_red: false,
        })
    }

    /// The value `shown` on one line.
    fn value_line<'text>(&self, shown: &'text ShownValue) -> AppearanceText<'text> {
        let line = self.line(&shown.text, self.style.alignment);
        AppearanceText {
            color: if shown.is_red { RED } else { line.color },
            ..line
        }
    }

    /// One line of text in the middle of the widget.
    fn line<'text>(&self, text: &'text str, alignment: Alignment) -> AppearanceText<'text> {
        AppearanceText {
            text,
            font: self.font,
            size: self.style.font_size,
            color: self.style.color,
            alignment,
            placement: TextPlacement::SingleLine,
            bounds: self.frame().content_bounds(),
        }
    }
}
