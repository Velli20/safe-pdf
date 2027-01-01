//! Fallback fonts tried for new text before one of them is embedded.

use pdf_font::FontSource;
use pdf_font_embedding::EmbeddedFont;
use pdf_object_writer::ObjectRef;
use pdf_text_engine::FontSystem;

use crate::{document_assets::DocumentAssets, error::WriteResult};

/// The fallback fonts that have characters of a text and may be embedded, in the order they are
/// tried. They are not in the document, so that it only gets those that are used.
#[derive(Default)]
pub(crate) struct FallbackFonts {
    /// Holds the fonts for shaping.
    assets: DocumentAssets,
    /// The fonts.
    fonts: Vec<FallbackFont>,
}

/// One of the fallback fonts.
struct FallbackFont {
    /// Its file.
    source: FontSource,
    /// The font in the assets of the [`FallbackFonts`].
    font: ObjectRef<EmbeddedFont>,
}

impl FallbackFonts {
    /// Loads the fonts of `system` for `text`. Those whose license forbids to embed them are left
    /// out.
    pub(crate) fn load(system: &FontSystem, text: &str) -> Self {
        let mut assets = DocumentAssets::default();
        let fonts = system
            .fallback_fonts_for(text)
            .into_iter()
            .filter_map(|source| {
                let font = assets.embed_font(source.clone()).ok()?;
                Some(FallbackFont { source, font })
            })
            .collect();
        Self { assets, fonts }
    }

    /// The index of the first font that has all of `text`.
    ///
    /// # Errors
    /// Fails when the text is too long.
    pub(crate) fn covering(&self, text: &str) -> WriteResult<Option<usize>> {
        for index in 0..self.fonts.len() {
            if self.has(index, text)? {
                return Ok(Some(index));
            }
        }
        Ok(None)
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

    /// The file of the font at `index`.
    pub(crate) fn source(&self, index: usize) -> Option<&FontSource> {
        self.fonts.get(index).map(|candidate| &candidate.source)
    }
}
