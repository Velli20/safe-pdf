//! Paints annotation appearance streams: widgets over rendered page content, text-entry
//! widgets with their live value, and stamp, note and free-text artwork into a viewport
//! cropped to the annotation.
use crate::{PdfRenderer, PdfRendererError};
use pdf_annotation_core::PaintedAppearance;
use pdf_canvas::{PageViewport, canvas_backend::CanvasBackend, pdf_canvas::PdfCanvas};
use pdf_document::page::PdfPage;
use pdf_graphics::{rect::Rect, transform::Transform};
use pdf_optional_content::OptionalContentState;
use pdf_resources::{form::FormXObject, resources::Resources};
use std::sync::Arc;

impl PdfRenderer {
    /// Paints `appearances` over page `page_index`, mapping the page through `viewport`.
    ///
    /// Call after the page content pass on the same backend. Glyphs are not recorded,
    /// so appearance text stays out of the page's selectable text. An appearance whose
    /// stream cannot be read is skipped without affecting the others.
    ///
    /// # Errors
    /// Returns an error if the page is missing or drawing an appearance fails.
    pub fn render_annotation_appearances<B: CanvasBackend>(
        &self,
        canvas_backend: &mut B,
        page_index: usize,
        viewport: &PageViewport,
        optional_content: &OptionalContentState,
        appearances: &[PaintedAppearance],
    ) -> Result<(), PdfRendererError> {
        if appearances.is_empty() {
            return Ok(());
        }
        let page = self.page(page_index)?;
        let mut canvas = PdfCanvas::new_with_viewport(
            canvas_backend,
            page,
            viewport,
            Arc::clone(&self.font_system),
        )?
        .with_image_cache(Arc::clone(&self.image_cache))
        .with_optional_content(optional_content)
        .with_fallback_fonts(self.form_resources(page_index).cloned());
        for appearance in appearances {
            let Some(form) = self.appearance_form(page_index, appearance) else {
                continue;
            };
            let Some(matrix) = appearance_matrix(&form, &appearance.rect) else {
                continue;
            };
            let resources = self.appearance_resources(&form, page)?;
            let live =
                self.live_value_content(&mut canvas, &form, resources.as_deref(), appearance);
            canvas.render_content_stream(
                live.as_ref().unwrap_or(&form.content_stream),
                Some(matrix),
                form.attributes.bbox.as_ref(),
                resources,
            )?;
        }
        Ok(())
    }

    /// The resources `form` is drawn with on `page`: its own, else the page's.
    pub(crate) fn appearance_resources(
        &self,
        form: &FormXObject,
        page: &PdfPage,
    ) -> Result<Option<Arc<Resources>>, PdfRendererError> {
        Ok(form
            .resources
            .as_ref()
            .map(|resources| resources.get())
            .transpose()?
            .or_else(|| page.resources.clone()))
    }

    /// The interactive form's `/DR`, where widget appearances on page `page_index` find fonts
    /// their own resources lack. Those of an added page can be added fonts.
    pub(crate) fn form_resources(&self, page_index: usize) -> Option<&Arc<Resources>> {
        let form = match self.added_page(page_index) {
            Some(added) => added.interactive_form(),
            None => self.document.interactive_form.as_ref(),
        };
        form?.default_resources.as_ref()
    }

    /// Loads the form XObject of the stream of `appearance` on page `page_index`, decoding it on
    /// first use.
    pub(crate) fn appearance_form(
        &self,
        page_index: usize,
        appearance: &PaintedAppearance,
    ) -> Option<Arc<FormXObject>> {
        let form = match self.added_page(page_index) {
            Some(added) => appearance.stream.load(added.objects()),
            None => appearance.stream.load(self.document.objects()),
        };
        form.ok()
    }
}

/// The form matrix composed with the map from its transformed `/BBox` onto `rect`.
///
/// Returns `None` when the transformed box has no area.
fn appearance_matrix(form: &FormXObject, rect: &Rect) -> Option<Transform> {
    let to_rect = form.attributes.bounds()?.transform_onto(rect)?;
    Some(to_rect.post_concatenated(&form.attributes.matrix))
}
