//! Generated annotation appearances.

use pdf_annotation_core::{kind::AnnotationKind, models::AnnotationContent, style::Alignment};
use pdf_graphics::{
    AlphaConstant, LineCap, LineJoin, LineStyle, PathFillType, geometry::Bounds, pdf_path::PdfPath,
    point::Point, polyline::Polyline, rect::Rect, transform::Transform,
};

use crate::{
    appearance_box::AppearanceBox,
    appearance_frame::{AppearanceFrame, AppearanceStreams},
    appearance_shapes::PlacedShapes,
    appearance_text::{AppearanceText, TextPlacement},
    color::ColorSpec,
    content_canvas::ContentCanvas,
    document_assets::DocumentAssets,
    error::{WriteError, WriteResult},
    font::EmbeddedFont,
    object_ref::ObjectRef,
    path_paint::{PathFill, PathPaint, PathStroke},
};

/// The width and height the note icon is designed at.
const NOTE_ICON_SIZE: f32 = 20.0;
/// The outline of the note icon: a speech bubble with its tip at the bottom.
const NOTE_BUBBLE: [Point; 7] = [
    Point { x: 0.5, y: 4.5 },
    Point { x: 0.5, y: 19.5 },
    Point { x: 19.5, y: 19.5 },
    Point { x: 19.5, y: 4.5 },
    Point { x: 8.5, y: 4.5 },
    Point { x: 6.5, y: 0.5 },
    Point { x: 4.5, y: 4.5 },
];
/// The heights of the lines of writing in the note icon.
const NOTE_LINES: [f32; 3] = [15.75, 12.0, 8.25];
/// The width of the outline of a stamp.
const STAMP_BORDER_WIDTH: f32 = 2.0;
/// The height of a stamp's text relative to the stamp.
const STAMP_TEXT_SCALE: f32 = 0.5;

/// The appearance of an annotation other than a widget, for viewers that do not generate
/// their own.
pub(crate) struct AnnotationAppearance<'a> {
    /// The annotation.
    content: &'a AnnotationContent,
    /// Where the annotation is.
    bounds: Rect,
    /// The font of its text.
    font: Option<ObjectRef<EmbeddedFont>>,
    /// The outlines it is drawn with, for the kinds that have any.
    shapes: Option<PlacedShapes>,
}

impl<'a> AnnotationAppearance<'a> {
    /// Creates the appearance of `content`, with its text in `font`.
    ///
    /// # Errors
    /// Fails when nothing states where the annotation is.
    pub(crate) fn new(
        content: &'a AnnotationContent,
        font: Option<ObjectRef<EmbeddedFont>>,
    ) -> WriteResult<Self> {
        let bounds = content.bounds()?;
        let shapes = content.shapes(&bounds).map(|shapes| PlacedShapes {
            shapes,
            placement: Transform::local_to_page(Point::new(bounds.left, bounds.bottom)),
        });
        Ok(Self {
            content,
            bounds,
            font,
            shapes,
        })
    }

    /// The part of the page the appearance covers, which viewers clip it to.
    pub(crate) fn rect(&self) -> Rect {
        let beyond = match &self.content.payload {
            // The outlines of these are drawn inside their bounds.
            AnnotationKind::Square | AnnotationKind::Circle => None,
            AnnotationKind::FreeText(decoration) => decoration.callout.as_ref().and_then(|line| {
                let reach = self.content.style.stroke_width();
                Some(line.bounds()?.inset(-reach))
            }),
            _ => self.shapes.as_ref().and_then(PlacedShapes::bounds),
        };
        beyond.map_or(self.bounds, |beyond| self.bounds.union(&beyond))
    }

    /// Draws the appearance; `None` for kinds that viewers show nothing of, or that are
    /// unknown.
    ///
    /// # Errors
    /// Fails when there is text but no font to draw it with.
    pub(crate) fn draw(
        &self,
        assets: &mut DocumentAssets,
    ) -> WriteResult<Option<AppearanceStreams>> {
        let has_appearance = !matches!(
            self.content.payload,
            AnnotationKind::Link(_) | AnnotationKind::Popup { .. } | AnnotationKind::Unknown { .. }
        );
        if !has_appearance {
            return Ok(None);
        }
        let frame = AppearanceFrame {
            bounds: self.rect(),
            opacity: AlphaConstant::new(self.content.style.opacity),
        };
        let form = frame.draw(assets, |canvas| self.draw_content(canvas))?;
        Ok(Some(AppearanceStreams::Single(form)))
    }

    /// Draws what this kind of annotation shows.
    fn draw_content(&self, canvas: &mut ContentCanvas<'_>) -> WriteResult<()> {
        if let Some(shapes) = &self.shapes {
            return shapes.draw(canvas);
        }
        match &self.content.payload {
            AnnotationKind::TextNote(_) => self.draw_note(canvas),
            AnnotationKind::FreeText(decoration) => {
                self.draw_free_text(decoration.callout.as_ref(), canvas)
            }
            AnnotationKind::Stamp(name) => self.draw_stamp(name, canvas),
            AnnotationKind::Caret(_) => {
                self.draw_caret(canvas);
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Draws a speech bubble with lines of writing, in the annotation's color on white.
    fn draw_note(&self, canvas: &mut ContentCanvas<'_>) -> WriteResult<()> {
        let bubble = Polyline::new(NOTE_BUBBLE.to_vec(), true).to_pdf_path();
        let mut writing = PdfPath::default();
        for height in NOTE_LINES {
            writing.move_to(3.0, height);
            writing.line_to(17.0, height);
        }
        let stroke = PathStroke {
            color: self.content.style.color.into(),
            line: LineStyle::default(),
        };
        let design = Rect::new(NOTE_ICON_SIZE, NOTE_ICON_SIZE);
        canvas.scoped(|canvas| {
            if let Some(placement) = design.transform_onto(&self.bounds) {
                canvas.transform(&placement);
            }
            let bubble_paint = PathPaint {
                fill: Some(PathFill {
                    color: ColorSpec::Gray(1.0),
                    rule: PathFillType::Winding,
                }),
                stroke: Some(stroke.clone()),
            };
            canvas.draw_path(&bubble, &bubble_paint);
            let writing_paint = PathPaint {
                fill: None,
                stroke: Some(stroke),
            };
            canvas.draw_path(&writing, &writing_paint);
            Ok(())
        })
    }

    /// Draws a box with text in it, and the line that leads from it to what it explains.
    fn draw_free_text(
        &self,
        callout: Option<&Polyline>,
        canvas: &mut ContentCanvas<'_>,
    ) -> WriteResult<()> {
        let style = &self.content.style;
        if let Some(callout) = callout {
            let line = PathPaint {
                fill: None,
                stroke: Some(PathStroke {
                    color: style.border_color.unwrap_or(style.color).into(),
                    line: LineStyle {
                        width: style.stroke_width(),
                        cap: LineCap::Round,
                        join: LineJoin::Round,
                        ..LineStyle::default()
                    },
                }),
            };
            canvas.draw_path(&callout.to_pdf_path(), &line);
        }
        let text_box = AppearanceBox {
            bounds: self.bounds,
            style,
        };
        text_box.draw(canvas)?;
        let text = AppearanceText {
            text: &self.content.text,
            font: self.font,
            size: style.font_size,
            color: style.color,
            alignment: style.alignment,
            placement: TextPlacement::Wrapped,
            bounds: text_box.content_bounds(),
        };
        text_box.draw_inside(canvas, |canvas| text.draw(canvas))
    }

    /// Draws a frame around the words of the stamp's name, as large as fits.
    fn draw_stamp(&self, name: &[u8], canvas: &mut ContentCanvas<'_>) -> WriteResult<()> {
        let color = self.content.style.color;
        let frame = PathPaint {
            fill: None,
            stroke: Some(PathStroke {
                color: color.into(),
                line: LineStyle {
                    width: STAMP_BORDER_WIDTH,
                    ..LineStyle::default()
                },
            }),
        };
        let outline = self.bounds.inset(STAMP_BORDER_WIDTH / 2.0);
        canvas.draw_path(&PdfPath::from(&outline), &frame);

        let label = StampLabel::from(name).0;
        if label.is_empty() {
            return Ok(());
        }
        let font = self.font.ok_or(WriteError::MissingAnnotationFont)?;
        let inside = self.bounds.inset(STAMP_BORDER_WIDTH * 2.0);
        let size = inside.height() * STAMP_TEXT_SCALE;
        let width = canvas.assets().shape(font, size, &label)?.width();
        let fit = (inside.width() / width).min(1.0);
        AppearanceText {
            text: &label,
            font: Some(font),
            size: size * fit,
            color,
            alignment: Alignment::Center,
            placement: TextPlacement::SingleLine,
            bounds: inside,
        }
        .draw(canvas)
    }

    /// Draws a wedge pointing up, which marks where text is inserted.
    fn draw_caret(&self, canvas: &mut ContentCanvas<'_>) {
        let Rect {
            left,
            top: bottom,
            right,
            bottom: top,
        } = self.bounds;
        let middle = (left + right) / 2.0;
        let mut wedge = PdfPath::default();
        wedge.move_to(left, bottom);
        wedge.quad_to(middle, bottom, middle, top);
        wedge.quad_to(middle, bottom, right, bottom);
        wedge.close();
        let paint = PathPaint {
            fill: Some(PathFill {
                color: self.content.style.color.into(),
                rule: PathFillType::Winding,
            }),
            stroke: None,
        };
        canvas.draw_path(&wedge, &paint);
    }
}

/// The words of a stamp's name, such as `NOT APPROVED` for `NotApproved`.
struct StampLabel(String);

impl From<&[u8]> for StampLabel {
    fn from(name: &[u8]) -> Self {
        let mut label = String::new();
        let mut follows_lowercase = false;
        for character in String::from_utf8_lossy(name).chars() {
            if follows_lowercase && character.is_uppercase() {
                label.push(' ');
            }
            follows_lowercase = character.is_lowercase();
            label.extend(character.to_uppercase());
        }
        Self(label)
    }
}
