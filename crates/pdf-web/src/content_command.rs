//! Changes that the browser host requests to the content of a page.

use pdf_graphics::{PaintMode, rect::Rect, transform::Transform};
use pdf_page_content::{PageContent, PageObject, PageObjectId, PageObjectKind, TextLine, TextSpan};
use pdf_writer::{ColorSpec, ObjectStyle, PageContentEditor, WriteError, WriteResult};
use serde::{Deserialize, Serialize};

use crate::error::WebResult;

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
    /// Moves and scales objects.
    Place {
        /// The objects.
        objects: Vec<usize>,
        /// The left, top, right and bottom edges of a rectangle in device coordinates.
        from: [f32; 4],
        /// The edges it is moved to.
        to: [f32; 4],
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
}

impl WebContentCommand {
    /// Decodes a command from JSON.
    ///
    /// # Errors
    /// Fails when `json` is not one.
    pub fn from_json(json: &str) -> WebResult<Self> {
        Ok(serde_json::from_str(json)?)
    }

    /// Makes the change to `page`, which `page_to_device` places in device coordinates.
    pub(crate) fn apply(
        &self,
        page: &mut PageContentEditor<'_>,
        page_to_device: &Transform,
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
            Self::Place { objects, from, to } => {
                let matrix =
                    placement(*from, *to, page_to_device).ok_or(WriteError::UnusableTransform)?;
                objects
                    .iter()
                    .try_for_each(|id| page.transform(PageObjectId(*id), &matrix))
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
        }
    }
}

/// The matrix in page space that maps the rectangle with the edges `from` in device coordinates
/// onto the one with the edges `to`, or `None` when there is none.
fn placement(from: [f32; 4], to: [f32; 4], page_to_device: &Transform) -> Option<Transform> {
    let rect = |[left, top, right, bottom]: [f32; 4]| Rect {
        left,
        top,
        right,
        bottom,
    };
    let mut matrix = *page_to_device;
    matrix
        .concat(&rect(from).transform_onto(&rect(to))?)
        .concat(&page_to_device.try_inverse().ok()?);
    Some(matrix)
}

/// Whether `object` is a path or text without a painted interior.
fn is_only_stroked(object: &PageObject) -> bool {
    match &object.kind {
        PageObjectKind::Path(path) => !path.is_filled,
        PageObjectKind::Text(text) => text.rendering_mode.paint_mode() == Some(PaintMode::Stroke),
        _ => false,
    }
}
