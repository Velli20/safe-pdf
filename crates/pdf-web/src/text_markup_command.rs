//! Requests to mark the selected text, and what they create.

use pdf_annotation_core::{TextMarkup, models::AnnotationId};
use pdf_graphics::{color::Color, quad::Quad};
use serde::{Deserialize, Serialize};

use crate::{error::WebResult, web_quad::WebQuad};

/// How to mark text, as the host sends it in JSON.
#[derive(Debug, Clone, Deserialize)]
pub struct WebTextMarkup {
    /// `highlight`, `underline`, `squiggly` or `strike_out`.
    pub kind: TextMarkup,
    /// The red, green and blue components of the color, from 0 to 1.
    pub color: [f32; 3],
    /// The opacity from 0 to 1. It is 1 when it is left out. Highlights let the text show through
    /// in any case.
    #[serde(default = "WebTextMarkup::default_opacity")]
    pub opacity: f32,
}

impl WebTextMarkup {
    /// Decodes a request from JSON.
    ///
    /// # Errors
    /// Fails when `json` is not one.
    pub fn from_json(json: &str) -> WebResult<Self> {
        Ok(serde_json::from_str(json)?)
    }

    /// The color as annotations have it.
    pub(crate) fn color(&self) -> Color {
        let [red, green, blue] = self.color;
        Color::from_rgb(red, green, blue)
    }

    /// The opacity of markup that does not state one.
    fn default_opacity() -> f32 {
        1.0
    }
}

/// Text on one page.
#[derive(Debug, Clone)]
pub struct PageTextArea {
    /// The number of the page.
    pub page: u32,
    /// The areas of the lines in page space, with the corners in reading order.
    pub quads: Vec<Quad>,
}

/// The selected text on one page, as the host gets it in JSON.
#[derive(Debug, Clone, Serialize)]
pub struct WebPageTextArea {
    /// The number of the page.
    pub page: u32,
    /// The areas of the lines. As the text is read, their corners are the top left, top right,
    /// bottom right and bottom left ones.
    pub quads: Vec<WebQuad>,
}

impl From<PageTextArea> for WebPageTextArea {
    fn from(area: PageTextArea) -> Self {
        Self {
            page: area.page,
            quads: area.quads.into_iter().map(WebQuad::from).collect(),
        }
    }
}

/// An annotation that marks text.
#[derive(Debug, Clone, Serialize)]
pub struct CreatedMarkup {
    /// The number of the page it is on, which the host has to request the annotations of again.
    pub page: u32,
    /// Its identity.
    pub id: AnnotationId,
}
