//! Whether text that is laid out again stays where it can be seen.

use pdf_graphics::{geometry::Translate, rect::Rect};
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
            PlacedContent::Kept { glyphs, distance } => {
                let glyphs = text.glyphs.get(glyphs.clone())?.iter();
                let visible = glyphs.filter(|glyph| glyph.is_visible());
                let overflows = visible.map(|glyph| {
                    let mut bounds = glyph.bounds;
                    bounds.translate(*distance);
                    bounds.distance_out_of(clip)
                });
                Some(overflows.fold(0.0, f32::max))
            }
            PlacedContent::New(new) => {
                let mut bounds = object.text_to_page()?.linear().map_rect(&Rect {
                    left: 0.0,
                    top: 0.0,
                    right: new.width,
                    bottom: LETTER_HEIGHT * text.parameters.font_size,
                });
                bounds.translate(self.start);
                Some(bounds.distance_out_of(clip))
            }
        }
    }
}
