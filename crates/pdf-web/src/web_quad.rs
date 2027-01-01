//! Areas of text, as the browser host gets them in JSON.

use pdf_graphics::{point::Point, quad::Quad};
use serde::{Deserialize, Serialize};

/// The horizontal and vertical coordinates of the four corners of an area in page space, which
/// `page_to_device` places on a mounted page.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WebQuad(pub [f32; 8]);

impl From<Quad> for WebQuad {
    fn from(quad: Quad) -> Self {
        let [a, b, c, d] = quad.corners;
        Self([a.x, a.y, b.x, b.y, c.x, c.y, d.x, d.y])
    }
}

impl From<WebQuad> for Quad {
    fn from(quad: WebQuad) -> Self {
        let [ax, ay, bx, by, cx, cy, dx, dy] = quad.0;
        Self {
            corners: [
                Point::new(ax, ay),
                Point::new(bx, by),
                Point::new(cx, cy),
                Point::new(dx, dy),
            ],
        }
    }
}
