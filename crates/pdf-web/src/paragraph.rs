//! Paragraphs that the browser host can edit, and the places of carets in them.

use std::ops::Range;

use pdf_graphics::{TextAlignment, point::Point, transform::Transform};
use pdf_page_content::{CaretPosition, PageContent, ParagraphText, TextParagraph};
use pdf_writer::ParagraphReplacement;
use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::*;

use crate::{
    error::{WebError, WebResult},
    paragraph_change::WebParagraphCorrections,
};

/// The error for a paragraph that is not there.
const NO_PARAGRAPH: WebError = WebError::InvalidInput("the page has no such paragraph");

/// Which paragraph of a page or form one is. It is only valid until the page changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebParagraphId {
    /// The index of the column of text it is in.
    pub column: usize,
    /// Its index in the column.
    pub index: usize,
}

/// A paragraph found on a page, as the browser host gets it in JSON.
///
/// Paragraphs are found from the positions and sizes of text, which can be wrong.
#[derive(Debug, Clone, Serialize)]
pub struct WebParagraph {
    /// Which one it is.
    pub id: WebParagraphId,
    /// The indices of its lines, which are those that `ContentItem` has.
    pub lines: Vec<usize>,
    /// Its left, top, right and bottom edges in device coordinates.
    pub bounds: [f32; 4],
    /// Its text. Rows are joined as they are read.
    pub text: String,
    /// The index of the first character after the list marker, among the Unicode characters of the
    /// text.
    pub text_start: usize,
    /// The font size of most of its first row, in points.
    pub font_size: f32,
    /// The distance between its baselines, in points; `None` for a single row.
    pub line_spacing: Option<f32>,
    /// How its rows fill the width: `start`, `center`, `end` or `justify`; `None` when they do not
    /// tell.
    pub alignment: Option<&'static str>,
    /// Whether most of the text is read from right to left.
    pub is_right_to_left: bool,
}

impl WebParagraph {
    /// The paragraphs of `content`, which `page_to_device` places in device coordinates.
    ///
    /// # Errors
    /// Fails when one of `corrections` is not possible.
    pub(crate) fn list(
        content: &PageContent,
        corrections: &WebParagraphCorrections,
        page_to_device: &Transform,
    ) -> WebResult<Vec<Self>> {
        let columns = corrections.columns(content).ok_or(NO_PARAGRAPH)?;
        let columns = columns.into_iter().enumerate();
        let paragraphs = columns.flat_map(|(column, found)| {
            let paragraphs = found.paragraphs.into_iter().enumerate();
            paragraphs.map(move |(index, paragraph)| FoundParagraph {
                id: WebParagraphId { column, index },
                paragraph,
            })
        });
        let described = paragraphs.filter_map(|found| found.describe(content, page_to_device));
        Ok(described.collect())
    }
}

/// A paragraph and which one it is.
struct FoundParagraph {
    /// Which one it is.
    id: WebParagraphId,
    /// The paragraph.
    paragraph: TextParagraph,
}

impl FoundParagraph {
    /// Describes it for the host; `None` when its text has no usable position.
    fn describe(self, content: &PageContent, page_to_device: &Transform) -> Option<WebParagraph> {
        let Self { id, paragraph } = self;
        let text = content.paragraph_text(&paragraph)?;
        let bounds = page_to_device.map_rect(&paragraph.bounds).normalized();
        Some(WebParagraph {
            id,
            bounds: [bounds.left, bounds.top, bounds.right, bounds.bottom],
            text: text.text(),
            text_start: text.text_start,
            font_size: text.rows.first()?.size,
            line_spacing: paragraph.line_spacing,
            alignment: paragraph.alignment.map(|alignment| match alignment {
                TextAlignment::Start => "start",
                TextAlignment::Center => "center",
                TextAlignment::End => "end",
                TextAlignment::Left => "left",
                TextAlignment::Right => "right",
                TextAlignment::Justify => "justify",
            }),
            is_right_to_left: paragraph.is_right_to_left,
            lines: paragraph.rows.into_iter().flatten().collect(),
        })
    }
}

/// New text for part of a paragraph, as the host sends it in JSON.
#[derive(Debug, Clone, Deserialize)]
pub struct WebParagraphReplacement {
    /// The index of the first character it replaces, among the Unicode characters of the
    /// paragraph.
    pub start: usize,
    /// The index after the last one. It inserts text when that is `start`.
    pub end: usize,
    /// The new text. Line breaks and tabs in it become spaces.
    pub text: String,
}

impl From<&WebParagraphReplacement> for ParagraphReplacement {
    fn from(replacement: &WebParagraphReplacement) -> Self {
        Self {
            characters: replacement.start..replacement.end,
            text: replacement.text.clone(),
        }
    }
}

/// The text of a paragraph as it was when the host asked for it, with the places of its characters
/// in device coordinates. The host frees it.
///
/// Characters are given by their index among the Unicode characters of the text. JavaScript strings
/// count some of them, such as emoji, as two; `Array.from(text)` does not.
#[wasm_bindgen]
pub struct WebParagraphText {
    /// The text.
    text: ParagraphText,
    /// Places the page in device coordinates.
    page_to_device: Transform,
    /// The inverse of that.
    device_to_page: Transform,
}

impl WebParagraphText {
    /// Reads the paragraph `id` of `content`, which `page_to_device` places in device coordinates.
    ///
    /// # Errors
    /// Fails when there is no such paragraph after `corrections`, or `page_to_device` cannot be inverted.
    pub(crate) fn read(
        content: &PageContent,
        corrections: &WebParagraphCorrections,
        id: WebParagraphId,
        page_to_device: &Transform,
    ) -> WebResult<Self> {
        let columns = corrections.columns(content).ok_or(NO_PARAGRAPH)?;
        let paragraph = columns
            .get(id.column)
            .and_then(|column| column.paragraphs.get(id.index));
        let text = paragraph.and_then(|paragraph| content.paragraph_text(paragraph));
        Ok(Self {
            text: text.ok_or(NO_PARAGRAPH)?,
            page_to_device: *page_to_device,
            device_to_page: page_to_device.try_inverse()?,
        })
    }
}

#[wasm_bindgen]
impl WebParagraphText {
    /// The text. Its rows are joined as they are read.
    pub fn text(&self) -> String {
        self.text.text()
    }

    /// The line that shows a caret before `character` on `row`, or at the end of the row: the
    /// horizontal and vertical coordinates of its end above the text, and of that below. Nothing
    /// when the row does not have that place.
    pub fn caret(&self, row: usize, character: usize) -> Option<Vec<f32>> {
        let caret = self.text.caret(CaretPosition { row, character })?;
        let start = self.page_to_device.map_point(caret.start);
        let end = self.page_to_device.map_point(caret.end);
        Some(vec![start.x, start.y, end.x, end.y])
    }

    /// The row and character of the caret nearest to a point, as `caret` takes them.
    pub fn caret_at(&self, x: f32, y: f32) -> Option<Vec<usize>> {
        let point = self.device_to_page.map_point(Point::new(x, y));
        let position = self.text.caret_at(point)?;
        Some(vec![position.row, position.character])
    }

    /// The areas of the characters from `start` to before `end`, one for each row that has some of
    /// them: the horizontal and vertical coordinates of its four corners, one area after another.
    pub fn selected_areas(&self, start: usize, end: usize) -> Vec<f32> {
        let areas = self.text.selected_areas(Range { start, end }).into_iter();
        let corners = areas.flat_map(|area| area.transformed(&self.page_to_device).corners);
        corners.flat_map(|corner| [corner.x, corner.y]).collect()
    }
}
