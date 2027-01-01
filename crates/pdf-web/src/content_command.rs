//! Changes that the browser host requests to the content of a page.

use pdf_font::FontSource;
use pdf_graphics::{PaintMode, rect::Rect, transform::Transform};
use pdf_page_content::{PageContent, PageObject, PageObjectId, PageObjectKind, TextLine, TextSpan};
use pdf_writer::{
    ColorSpec, DrawingOrder, NewText, ObjectStyle, PageContentEditor, ParagraphStyle, WriteError,
    WriteResult,
};
use serde::{Deserialize, Serialize};

use crate::{
    error::WebResult,
    new_content::{NewTextFonts, WebFont, WebShape, WebShapePaint},
    paragraph::{WebParagraphId, WebParagraphReplacement},
    paragraph_change::WebParagraphChange,
};

/// Something on a page that can be selected: a line of text, or another object.
///
/// It is only valid until the page changes.
#[derive(Debug, Clone, Serialize)]
pub struct ContentItem {
    /// The identities of its objects.
    pub objects: Vec<usize>,
    /// What it is: `text`, `path`, `image`, `form` or `shading`.
    pub kind: &'static str,
    /// Its left, top, right and bottom edges in device coordinates.
    pub bounds: [f32; 4],
    /// The index of the line, if it is text.
    pub line: Option<usize>,
    /// Its text.
    pub text: Option<String>,
    /// The size its text starts with, in points.
    pub font_size: Option<f32>,
}

impl ContentItem {
    /// The visible parts of `content`, in drawing order, with the text last.
    pub(crate) fn list(content: &PageContent, page_to_device: &Transform) -> Vec<Self> {
        let place = |bounds: Rect| {
            let bounds = page_to_device.map_rect(&bounds).normalized();
            [bounds.left, bounds.top, bounds.right, bounds.bottom]
        };
        let object_item = |object: &PageObject| {
            if matches!(object.kind, PageObjectKind::Text(_)) {
                return None;
            }
            Some(Self {
                objects: vec![object.id.0],
                kind: object.kind.name(),
                bounds: place(object.bounds?),
                line: None,
                text: None,
                font_size: None,
            })
        };
        let line_item = |(index, line): (usize, &TextLine)| {
            let first = content.object(*line.objects.first()?)?;
            Some(Self {
                objects: line.objects.iter().map(|id| id.0).collect(),
                kind: first.kind.name(),
                bounds: place(line.bounds?),
                line: Some(index),
                text: Some(line.text()),
                font_size: first.font_size(),
            })
        };
        let objects = content.objects.iter().filter_map(object_item);
        let lines = content.lines.iter().enumerate().filter_map(line_item);
        objects.chain(lines).collect()
    }
}

/// A change to one page, as the host sends it in JSON.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebContentCommand {
    /// Changes the text of a line.
    ReplaceLine {
        /// The index of the line.
        line: usize,
        /// Its new text.
        text: String,
    },
    /// Changes parts of a paragraph and breaks its lines again. Lines that are added are drawn over
    /// what is below the paragraph.
    ReplaceInParagraph {
        /// The paragraph.
        paragraph: WebParagraphId,
        /// The changes, which do not overlap.
        replacements: Vec<WebParagraphReplacement>,
    },
    /// Changes the text and look of a paragraph, and breaks its lines again where that needs it.
    ChangeParagraph(WebParagraphChange),
    /// Moves and scales objects.
    Place {
        /// The objects.
        objects: Vec<usize>,
        /// The left, top, right and bottom edges of a rectangle in device coordinates.
        from: [f32; 4],
        /// The edges it is moved to.
        to: [f32; 4],
    },
    /// Turns objects.
    Rotate {
        /// The objects.
        objects: Vec<usize>,
        /// The clockwise angle as the page is displayed, in degrees.
        degrees: f32,
        /// The point that stays in its place, in device coordinates.
        center: [f32; 2],
    },
    /// Shows only a part of an image. The rest is hidden, not removed.
    Crop {
        /// The image.
        object: usize,
        /// The left, top, right and bottom edges of that part in device coordinates. An image
        /// that is not upright shows all of the smallest part along its own edges that covers it.
        bounds: [f32; 4],
    },
    /// Draws copies of objects above everything on the page. They are not tagged.
    Duplicate {
        /// The objects.
        objects: Vec<usize>,
        /// The distance from the originals to the right and down, in device coordinates.
        offset: [f32; 2],
    },
    /// Moves objects in the drawing order, which can give all objects other identities.
    Arrange {
        /// The objects.
        objects: Vec<usize>,
        /// Where they go.
        to: WebDrawingOrder,
    },
    /// Removes objects.
    Delete {
        /// The objects.
        objects: Vec<usize>,
    },
    /// Changes the look of text and paths.
    Restyle {
        /// The objects.
        objects: Vec<usize>,
        /// The red, green and blue components of the new color, from 0 to 1.
        color: Option<[f32; 3]>,
        /// The new size of text, in points.
        font_size: Option<f32>,
    },
    /// Adds text above the content of the page. It is upright when the page is displayed.
    AddText {
        /// The text. Line breaks in it are kept.
        text: String,
        /// The left, top, right and bottom edges of its box in device coordinates. Lines are
        /// broken to fit the width; those that do not fit the height continue below.
        bounds: [f32; 4],
        /// Its font. Characters it lacks are drawn in the bundled sans serif font, or else in
        /// a fallback font.
        font: WebFont,
        /// Its size, in points.
        font_size: f32,
        /// The red, green and blue components of its color, from 0 to 1.
        color: [f32; 3],
    },
    /// Adds a shape above the content of the page.
    AddShape {
        /// Its outline.
        shape: WebShape,
        /// How it is painted.
        #[serde(flatten)]
        paint: WebShapePaint,
    },
}

/// Where objects go in the drawing order.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebDrawingOrder {
    /// Above everything.
    Front,
    /// Below everything.
    Back,
    /// Above the next object that overlaps them.
    Forward,
    /// Below the previous object that overlaps them.
    Backward,
}

impl From<WebDrawingOrder> for DrawingOrder {
    fn from(order: WebDrawingOrder) -> Self {
        match order {
            WebDrawingOrder::Front => Self::Front,
            WebDrawingOrder::Back => Self::Back,
            WebDrawingOrder::Forward => Self::Forward,
            WebDrawingOrder::Backward => Self::Backward,
        }
    }
}

impl WebContentCommand {
    /// Decodes a command from JSON.
    ///
    /// # Errors
    /// Fails when `json` is not one.
    pub fn from_json(json: &str) -> WebResult<Self> {
        Ok(serde_json::from_str(json)?)
    }

    /// The programs of the fonts that the change draws new text with, taken from `fonts`.
    ///
    /// # Errors
    /// Fails when a font is unknown or not available, or a shape cannot be painted.
    pub(crate) fn prepare(&self, fonts: &NewTextFonts) -> WebResult<Vec<FontSource>> {
        match self {
            Self::AddText { font, text, .. } => fonts.choose(*font, text),
            Self::ChangeParagraph(change) => change.fonts(fonts),
            Self::AddShape { paint, .. } => paint.validate().map(|()| Vec::new()),
            _ => Ok(Vec::new()),
        }
    }

    /// Makes the change to `page`, which `page_to_device` places in device coordinates. `fonts`
    /// is what [`Self::prepare`] returned.
    pub(crate) fn apply(
        &self,
        page: &mut PageContentEditor<'_>,
        page_to_device: &Transform,
        fonts: &[FontSource],
    ) -> WriteResult<()> {
        match self {
            Self::ReplaceLine { line, text } => {
                let lines = &page.content().lines;
                let replaced = lines.get(*line).ok_or(WriteError::UnknownText)?;
                let span = TextSpan {
                    line: *line,
                    characters: 0..replaced.characters.len(),
                };
                page.replace_text(&span, text, None)
            }
            Self::ReplaceInParagraph {
                paragraph,
                replacements,
            } => {
                let columns = page.content().text_columns();
                let column = columns.get(paragraph.column);
                let column = column.ok_or(WriteError::UnknownText)?;
                let replacements: Vec<_> = replacements.iter().map(Into::into).collect();
                page.replace_in_paragraph(column, paragraph.index, &replacements, None)
            }
            Self::ChangeParagraph(change) => change.apply(page, fonts),
            Self::Place { objects, from, to } => {
                let placement = Rect::from(*from).transform_onto(&Rect::from(*to));
                let placement = placement.ok_or(WriteError::UnusableTransform)?;
                transform_all(page, objects, &in_page(&placement, page_to_device)?)
            }
            Self::Rotate {
                objects,
                degrees,
                center: [x, y],
            } => {
                // Device coordinates grow downwards, which makes positive angles clockwise.
                let mut turn = Transform::from_translate(-x, -y);
                turn.rotate(degrees.to_radians()).translate(*x, *y);
                transform_all(page, objects, &in_page(&turn, page_to_device)?)
            }
            Self::Crop { object, bounds } => {
                let id = PageObjectId(*object);
                let image = page.content().object(id);
                let image = image.ok_or(WriteError::UnknownPageObject(id))?;
                let image_to_device = page_to_device.post_concatenated(&image.transform);
                let visible = image_to_device
                    .inverse_map_rect(&Rect::from(*bounds))
                    .map_err(|_| WriteError::InvalidCrop)?;
                page.crop_image(id, &visible)
            }
            Self::Duplicate {
                objects,
                offset: [x, y],
            } => {
                let objects: Vec<_> = objects.iter().copied().map(PageObjectId).collect();
                let offset = in_page(&Transform::from_translate(*x, *y), page_to_device)?;
                page.duplicate(&objects, &offset)
            }
            Self::Arrange { objects, to } => {
                let objects: Vec<_> = objects.iter().copied().map(PageObjectId).collect();
                page.reorder(&objects, (*to).into())
            }
            Self::Delete { objects } => objects
                .iter()
                .try_for_each(|id| page.delete(PageObjectId(*id))),
            Self::Restyle {
                objects,
                color,
                font_size,
            } => objects.iter().try_for_each(|id| {
                let id = PageObjectId(*id);
                let object = page.content().object(id);
                let is_outline = object.is_some_and(is_only_stroked);
                let color = color.map(ColorSpec::Rgb);
                let (fill, stroke) = if is_outline {
                    (None, color)
                } else {
                    (color, None)
                };
                let style = ObjectStyle {
                    fill,
                    stroke,
                    font_size: *font_size,
                };
                page.restyle(id, style)
            }),
            Self::AddText {
                text,
                bounds,
                font_size,
                color,
                ..
            } => {
                let assets = page.assets();
                let fonts = fonts.iter().map(|font| assets.embed_font(font.clone()));
                let text = NewText {
                    text: text.clone(),
                    fonts: fonts.collect::<WriteResult<_>>()?,
                    size: *font_size,
                    color: ColorSpec::Rgb(*color),
                    style: ParagraphStyle::default(),
                };
                let bounds = page_to_device.inverse_map_rect(&Rect::from(*bounds));
                page.add_text(&bounds.map_err(|_| WriteError::InvalidPlacement)?, &text)
            }
            Self::AddShape { shape, paint } => {
                let device_to_page = page_to_device
                    .try_inverse()
                    .map_err(|_| WriteError::InvalidPlacement)?;
                let path = shape
                    .path(&device_to_page)
                    .ok_or(WriteError::InvalidPlacement)?;
                page.draw(|canvas| {
                    canvas.draw_path(&path, &paint.to_paint());
                    Ok(())
                })
            }
        }
    }
}

/// The matrix in page space that does what `matrix` does in the device coordinates that
/// `page_to_device` places the page in.
fn in_page(matrix: &Transform, page_to_device: &Transform) -> WriteResult<Transform> {
    let device_to_page = page_to_device
        .try_inverse()
        .map_err(|_| WriteError::UnusableTransform)?;
    let mut in_page = *page_to_device;
    in_page.concat(matrix).concat(&device_to_page);
    Ok(in_page)
}

/// Maps `objects` of `page` through `matrix`, which works in page space.
fn transform_all(
    page: &mut PageContentEditor<'_>,
    objects: &[usize],
    matrix: &Transform,
) -> WriteResult<()> {
    objects
        .iter()
        .try_for_each(|id| page.transform(PageObjectId(*id), matrix))
}

/// Whether `object` is a path or text without a painted interior.
fn is_only_stroked(object: &PageObject) -> bool {
    object.kind.paint_mode() == Some(PaintMode::Stroke)
}
