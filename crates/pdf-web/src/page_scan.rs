//! Scanned pages, and the text that the host recognized on them.

use pdf_graphics::{PageImage, Size, quad::Quad, rect::Rect};
use pdf_page_content::PageScan;
use pdf_scan::Skew;
use pdf_writer::{RecognizedLine, RecognizedText, RecognizedWord};
use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::*;

use crate::{error::WebResult, web_quad::WebQuad};

/// What tells whether a page is a scan, as the host gets it in JSON.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct WebPageScan {
    /// The part of the visible page that images cover, from 0 to 1.
    pub coverage: f32,
    /// The pixels per inch of the large images; `null` without images.
    pub resolution: Option<f32>,
    /// Whether the page shows text that is not part of an image.
    pub has_visible_text: bool,
    /// Whether the page has text that is invisible or below an image.
    pub has_hidden_text: bool,
    /// Whether images cover most of the page.
    pub is_scan: bool,
    /// Whether the page is a scan without any text.
    pub needs_recognition: bool,
    /// The pixels per point to draw the page with for recognizing its text. It gives between 300
    /// and 600 DPI, and fewer on very large pages. Some browsers limit canvases to fewer pixels.
    pub recognition_scale: f32,
}

impl WebPageScan {
    /// Describes `scan` of a page with the displayed size `size`.
    pub fn new(scan: &PageScan, size: Size) -> Self {
        Self {
            coverage: scan.coverage,
            resolution: scan.resolution,
            has_visible_text: scan.has_visible_text,
            has_hidden_text: scan.has_hidden_text,
            is_scan: scan.is_scan(),
            needs_recognition: scan.needs_recognition(),
            recognition_scale: scan.recognition_scale(size),
        }
    }
}

/// The text that was recognized on an image of a page, as the host sends it in JSON.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebRecognizedText {
    /// The width of the image, which shows the whole page as it is displayed. Positions are in the
    /// same unit from the top left corner of the image.
    pub width: f32,
    /// The height of the image.
    pub height: f32,
    /// The lines in the order they are read.
    pub lines: Vec<WebRecognizedLine>,
}

/// Words that stand on one line.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebRecognizedLine {
    /// The words in the order they are read, also when that is from right to left.
    pub words: Vec<WebRecognizedWord>,
}

/// A word, or another piece of text.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebRecognizedWord {
    /// The text in the order it is read.
    pub text: String,
    /// The area on the image.
    pub area: WebRecognizedArea,
    /// Whether a space divides it from the next word of the line. When it is left out, one does
    /// unless the script is written without spaces.
    #[serde(default)]
    pub is_followed_by_space: Option<bool>,
}

/// The area of a word on the image.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebRecognizedArea {
    /// The left, top, right and bottom edges, for upright text.
    Bounds([f32; 4]),
    /// The corners around it, of which the first two are the top left and top right one of the text
    /// when it is held upright. For vertical text, they are the right corners of the line.
    Corners(WebQuad),
}

impl WebRecognizedText {
    /// Decodes a text from JSON.
    ///
    /// # Errors
    /// Fails when `json` is not one.
    pub fn from_json(json: &str) -> WebResult<Self> {
        Ok(serde_json::from_str(json)?)
    }
}

impl From<WebRecognizedText> for RecognizedText {
    fn from(text: WebRecognizedText) -> Self {
        Self {
            image_size: Size::new(text.width, text.height),
            lines: text.lines.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<WebRecognizedLine> for RecognizedLine {
    fn from(line: WebRecognizedLine) -> Self {
        Self {
            words: line.words.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<WebRecognizedWord> for RecognizedWord {
    fn from(word: WebRecognizedWord) -> Self {
        let area = match word.area {
            WebRecognizedArea::Bounds(edges) => Quad::from(Rect::from(edges)),
            WebRecognizedArea::Corners(corners) => corners.into(),
        };
        let mut recognized = Self::new(word.text, area);
        if let Some(is_followed_by_space) = word.is_followed_by_space {
            recognized.is_followed_by_space = is_followed_by_space;
        }
        recognized
    }
}

/// Measures how far the lines on an image of a whole page are turned, as the clockwise angle in
/// degrees that `straighten_page` takes. `rgba` holds its pixels, such as those that `getImageData`
/// returns.
///
/// Returns `undefined` when that cannot be told: without enough text, or when it is turned by 15
/// degrees or more.
#[wasm_bindgen]
pub fn measure_skew(rgba: &[u8], width: usize, height: usize) -> Result<Option<f32>, JsValue> {
    let image = PageImage::new(width, height, rgba);
    let image = image.map_err(|error| JsValue::from_str(&error.to_string()))?;
    Ok(Skew::measure(&image).map(|skew| skew.degrees))
}
