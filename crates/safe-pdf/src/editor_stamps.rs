//! Page headers, footers and watermarks of documents.

use std::collections::BTreeSet;

use pdf_font::{PdfFontSpec, Standard14Font};
use pdf_graphics::rect::Rect;
use pdf_text_engine::WantedFont;
use pdf_writer::{
    ColorSpec, EmbeddedFont, NewText, ObjectRef, PageBands, PageNumber, ParagraphStyle, Stamp,
    Watermark, WriteResult,
};

use crate::{Editor, Error};

impl Editor {
    /// Embeds the fonts that new text with the characters of `text` needs: the standard font, and
    /// fallback fonts that may be embedded when it lacks some of them.
    pub fn embed_fonts_for(&mut self, text: &str) -> Result<Vec<ObjectRef<EmbeddedFont>>, Error> {
        let mut new = NewText {
            text: text.to_owned(),
            fonts: self.standard_font()?.into_iter().collect(),
            size: 1.0,
            color: ColorSpec::Gray(0.0),
            style: ParagraphStyle::default(),
        };
        let editor = self.document_editor();
        let lacking = new.undrawable_characters(&editor.assets().fonts)?;
        let like = PdfFontSpec::from(Standard14Font::Helvetica);
        let fallback = editor
            .font_system()
            .fallback_fonts_for(&WantedFont::like(&like), &lacking);
        for font in fallback {
            // The license of some fonts forbids to embed them.
            if let Ok(font) = editor.assets().embed_font(font.source) {
                new.fonts.push(font);
            }
        }
        Ok(new.fonts)
    }

    /// Draws `watermark` on each of `pages`. [`Self::stamps`] finds it there.
    ///
    /// When this fails, the document stays as it was.
    pub fn add_watermark(
        &mut self,
        pages: &BTreeSet<usize>,
        watermark: &Watermark,
    ) -> Result<(), Error> {
        Ok(self.document_editor().add_watermark(pages, watermark)?)
    }

    /// Draws the header and footer that `bands` returns for each of `pages` into its margins.
    /// [`Self::stamps`] finds them there by `name`. Each edge of `margins` is the space between
    /// that edge of the displayed page and the content.
    ///
    /// When this fails, the document stays as it was.
    pub fn add_page_bands(
        &mut self,
        pages: &BTreeSet<usize>,
        name: &str,
        margins: &Rect,
        bands: impl FnMut(PageNumber) -> WriteResult<PageBands>,
    ) -> Result<(), Error> {
        let editor = self.document_editor();
        Ok(editor.add_page_bands(pages, name, margins, bands)?)
    }

    /// The headers, footers and watermarks of the page at `index` that are marked as such, also by
    /// other software, in drawing order.
    pub fn stamps(&mut self, index: usize) -> Result<Vec<Stamp>, Error> {
        Ok(self.document_editor().stamps(index)?)
    }

    /// Removes those of [`Self::stamps`] that `is_removed` returns `true` for, and returns their
    /// number.
    pub fn remove_stamps(
        &mut self,
        index: usize,
        is_removed: impl FnMut(&Stamp) -> bool,
    ) -> Result<usize, Error> {
        Ok(self.document_editor().remove_stamps(index, is_removed)?)
    }
}
