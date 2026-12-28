//! Searches that the browser host requests, and what they find.

use pdf_graphics::quad::Quad;
use pdf_page_content::{TextMatch, TextQuery};
use serde::{Deserialize, Serialize};

use crate::error::WebResult;

/// Text to search for, as the host sends it in JSON.
#[derive(Debug, Clone, Deserialize)]
pub struct WebTextQuery {
    /// The text. A space in it matches any gap between words, and nothing matches an empty text.
    pub text: String,
    /// Whether upper and lower case letters differ. They do not when it is left out.
    #[serde(default)]
    pub matches_case: bool,
    /// Whether matches next to a letter, digit or underscore are left out.
    #[serde(default)]
    pub whole_words: bool,
}

impl WebTextQuery {
    /// Decodes a query from JSON.
    ///
    /// # Errors
    /// Fails when `json` is not one.
    pub fn from_json(json: &str) -> WebResult<Self> {
        Ok(serde_json::from_str(json)?)
    }
}

impl From<WebTextQuery> for TextQuery {
    fn from(query: WebTextQuery) -> Self {
        let WebTextQuery {
            text,
            matches_case,
            whole_words,
        } = query;
        Self {
            text,
            matches_case,
            whole_words,
        }
    }
}

/// A place where searched text occurs on a page.
#[derive(Debug, Clone, Serialize)]
pub struct WebTextMatch {
    /// The text on the page, with the letters that ligatures stand for.
    pub text: String,
    /// The nearest text before it on its line.
    pub before: String,
    /// The nearest text after it on its line.
    pub after: String,
    /// The areas it covers. Each has the horizontal and vertical coordinates of four corners in
    /// page space, which `page_to_device` places on a mounted page.
    pub quads: Vec<[f32; 8]>,
}

impl From<TextMatch> for WebTextMatch {
    fn from(found: TextMatch) -> Self {
        let TextMatch {
            text,
            before,
            after,
            quads,
        } = found;
        let coordinates = |quad: Quad| {
            let [a, b, c, d] = quad.corners;
            [a.x, a.y, b.x, b.y, c.x, c.y, d.x, d.y]
        };
        Self {
            text,
            before,
            after,
            quads: quads.into_iter().map(coordinates).collect(),
        }
    }
}
