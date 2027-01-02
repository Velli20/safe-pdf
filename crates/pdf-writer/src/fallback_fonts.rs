//! Fallback fonts tried for new text before one of them is embedded.

use std::ops::Range;

use pdf_font_embedding::EmbeddedFont;
use pdf_object_writer::ObjectRef;
use pdf_text_engine::FallbackFont;

use crate::{document_assets::DocumentAssets, error::WriteResult};

/// Fallback fonts that may be embedded, in the order they are tried. They are not in the document,
/// so that it only gets those that are used.
#[derive(Default)]
pub(crate) struct FallbackFonts {
    /// Holds the fonts for shaping.
    assets: DocumentAssets,
    /// The fonts.
    fonts: Vec<EmbeddableFont>,
}

/// One of the fallback fonts.
struct EmbeddableFont {
    /// Its file, and what it is.
    fallback: FallbackFont,
    /// The font in the assets of the [`FallbackFonts`].
    font: ObjectRef<EmbeddedFont>,
}

impl FallbackFonts {
    /// Adds those of `fonts` whose license does not forbid to embed them, unless they are there.
    /// Returns the indices of the added ones.
    pub(crate) fn add(&mut self, fonts: Vec<FallbackFont>) -> Range<usize> {
        let start = self.fonts.len();
        for fallback in fonts {
            let Ok(font) = self.assets.embed_font(fallback.source.clone()) else {
                continue;
            };
            if self.fonts.iter().all(|known| known.font != font) {
                self.fonts.push(EmbeddableFont { fallback, font });
            }
        }
        start..self.fonts.len()
    }

    /// Whether the font at `index` has all of `text`.
    ///
    /// # Errors
    /// Fails when the text is too long.
    pub(crate) fn has(&self, index: usize, text: &str) -> WriteResult<bool> {
        let Some(candidate) = self.fonts.get(index) else {
            return Ok(false);
        };
        // Shaping also finds a glyph for a letter and its accent together. The size does not
        // matter for that.
        let shaped = self.assets.shape(candidate.font, 1.0, text)?;
        Ok(shaped.is_complete())
    }

    /// The font at `index`.
    pub(crate) fn get(&self, index: usize) -> Option<&FallbackFont> {
        self.fonts.get(index).map(|candidate| &candidate.fallback)
    }
}
