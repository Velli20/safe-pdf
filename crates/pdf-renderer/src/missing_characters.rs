//! Reports the characters of a page that no available font can draw, and the fonts that are drawn
//! instead of others.

use pdf_annotation_core::PaintedAppearance;
use pdf_page_content::{PageText, SubstitutedFonts};
use pdf_resources::{font_selection::FontSelection, resources::Resources};
use pdf_text_engine::MissingCharacters;

use crate::{PdfRenderer, PdfRendererError};

impl PdfRenderer {
    /// The characters on the page at zero-based `page_index`, and in the annotation
    /// `appearances` painted over it, that no available font can draw. Nothing is drawn for it.
    /// [`FontSystem::add_fallback_font`](pdf_text_engine::FontSystem::add_fallback_font) of
    /// [`Self::font_system`] adds a font for them.
    ///
    /// Text in hidden layers counts too. Characters the document does not name are not known.
    ///
    /// # Errors
    /// Fails when there is no such page, or its content or the resources of an appearance cannot
    /// be read.
    pub fn missing_characters(
        &self,
        page_index: usize,
        appearances: &[PaintedAppearance],
    ) -> Result<MissingCharacters, PdfRendererError> {
        let mut missing = self.page_text(page_index)?.missing_characters();
        for appearance in appearances {
            if let Some(text) = self.appearance_text(page_index, appearance)? {
                missing.extend(text.missing_characters().characters());
            }
        }
        Ok(missing)
    }

    /// The fonts that are drawn instead of those that the page at zero-based `page_index`, and the
    /// annotation `appearances` painted over it, ask for. Nothing is drawn for it. Text in hidden
    /// layers counts too.
    ///
    /// # Errors
    /// As [`Self::missing_characters`].
    pub fn substituted_fonts(
        &self,
        page_index: usize,
        appearances: &[PaintedAppearance],
    ) -> Result<SubstitutedFonts, PdfRendererError> {
        let fonts = self.font_system();
        let mut substituted = self.page_text(page_index)?.substituted_fonts(fonts);
        for appearance in appearances {
            if let Some(text) = self.appearance_text(page_index, appearance)? {
                substituted.extend(text.substituted_fonts(fonts));
            }
        }
        Ok(substituted)
    }

    /// The text that `appearance` on the page `page_index` shows, or `None` when its stream
    /// cannot be read, so that it is not drawn either.
    fn appearance_text(
        &self,
        page_index: usize,
        appearance: &PaintedAppearance,
    ) -> Result<Option<PageText>, PdfRendererError> {
        let Some(form) = self.appearance_form(page_index, appearance) else {
            return Ok(None);
        };
        let resources = self.appearance_resources(&form, self.page(page_index)?)?;
        let resources: &Resources = &resources.unwrap_or_default();
        let form_fonts = self.form_resources(page_index).map(AsRef::as_ref);
        let live = appearance.text.as_ref().and_then(|text| {
            let selection = FontSelection::new(&text.font, Some(resources), form_fonts);
            let font = self.font_system.load_pdf_font(selection.spec()).ok()?;
            self.live_value_in(font, &form, text)
        });
        let content = live.as_ref().unwrap_or(&form.content_stream);
        Ok(Some(PageText::read_appearance(
            content,
            resources,
            form_fonts,
            &self.font_system,
        )))
    }
}
