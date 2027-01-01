//! Whether text that is laid out again stays where it can be seen.

use pdf_graphics::{geometry::Translate, point::Point, rect::Rect};
use pdf_page_content::PageObject;

use crate::{
    error::{WriteError, WriteResult},
    placed_text::{ObjectLayout, PlacedContent, PlacedText},
};

/// How far text can reach out of its clip, in fractions of the font size, if it did not before.
/// Clips are often drawn tightly around lines.
const LARGEST_OVERFLOW: f32 = 0.15;
/// The height of most letters, in fractions of the font size.
const LETTER_HEIGHT: f32 = 0.7;

impl ObjectLayout {
    /// Fails when it moves the text of `object` out of the clip that is drawn in.
    ///
    /// # Errors
    /// Fails too when the object is not text.
    pub(crate) fn check_visible(&self, object: &PageObject) -> WriteResult<()> {
        let Some(clip) = &object.clip else {
            return Ok(());
        };
        let text = object.text().ok_or(WriteError::UnknownText)?;
        let size = object.font_size().unwrap_or_default();
        let visible = text.glyphs.iter().filter(|glyph| glyph.is_visible());
        let hidden = visible.map(|glyph| glyph.bounds.distance_out_of(clip));
        let most = hidden.fold(LARGEST_OVERFLOW * size, f32::max);
        for part in &self.parts {
            let overflow = part.overflow(object, clip);
            if overflow.ok_or(WriteError::UnknownText)? > most {
                return Err(WriteError::UneditableObject(
                    "its text would leave the area it is clipped to",
                ));
            }
        }
        Ok(())
    }
}

impl PlacedText {
    /// How far it reaches out of `clip` as part of `object`; `None` when that has no such text.
    fn overflow(&self, object: &PageObject, clip: &Rect) -> Option<f32> {
        let text = object.text()?;
        match &self.content {
            PlacedContent::Kept { glyphs, origin } => {
                let glyphs = text.glyphs.get(glyphs.clone())?.iter();
                let visible = glyphs.filter(|glyph| glyph.is_visible());
                let overflows = visible.map(|glyph| {
                    let Rect {
                        left,
                        top,
                        right,
                        bottom,
                    } = glyph.bounds;
                    let first = self.place(*origin, Point::new(left, top));
                    let second = self.place(*origin, Point::new(right, bottom));
                    Rect::from([first.x, first.y, second.x, second.y]).distance_out_of(clip)
                });
                Some(overflows.fold(0.0, f32::max))
            }
            PlacedContent::New(new) => {
                let size = self.scale * text.parameters.font_size;
                let width = self.scale * new.width;
                let area = if text.is_horizontal() {
                    [0.0, 0.0, width, LETTER_HEIGHT * size]
                } else {
                    let side = LETTER_HEIGHT * size / 2.0;
                    [-side, -width, side, 0.0]
                };
                let to_page = object.text_to_page()?.linear();
                let mut bounds = to_page.map_rect(&Rect::from(area));
                bounds.translate(self.start);
                Some(bounds.distance_out_of(clip))
            }
        }
    }
}
