//! Web orchestration separates existing page rendering from annotation presentation.

use crate::{
    WebViewport,
    annotation_overlay::{PreparedAnnotationOverlay, WebAnnotationOverlay},
    error::{WebError as Error, WebResult},
};
use pdf_annotation_core::{PaintedAppearance, models::AnnotationId};
use pdf_document::{document::PdfDocument, page::PdfPage, revised_page::RevisedPage};
use pdf_graphics::size::Size;
use pdf_graphics_web::WebCanvasBackend;
use pdf_page_content::{PageContent, PageScan, SubstitutedFonts, TextMatch, TextQuery};
use pdf_renderer::{PageTextLayout, PdfRenderer};
use pdf_text_engine::{FontSystem, MissingCharacters};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
};

/// Results of one page-content pass and independently prepared annotation presentation.
pub struct WebPageOutput {
    /// Existing glyph layout captured with PdfCanvas::with_text_recording.
    pub text_layout: Arc<PageTextLayout>,
    /// Logical device dimensions used to create both glyph and page geometry.
    pub device_size: Size,
    /// Page content revision used by text layout ingestion.
    pub content_revision: u32,
    /// Native annotation presentation, independent of page pixels.
    pub annotations: PreparedAnnotationOverlay,
}

/// The font a text entry's value is edited in, for a browser `FontFace`.
pub struct FieldFont {
    /// A family name unique to the program, so entries sharing a font share one face.
    pub family: String,
    /// The program, mapped by Unicode onto the glyphs the canvas paints the value with.
    pub data: Vec<u8>,
    /// The distance between baselines, in ems, the canvas paints a multiline value with.
    pub line_height: f32,
}

/// Thin orchestration around PdfRenderer; no new content-stream or font rendering engine.
pub struct WebPageRenderer {
    renderer: PdfRenderer,
}

impl WebPageRenderer {
    /// Renders page content of the document `renderer` owns.
    pub fn new(renderer: PdfRenderer) -> Self {
        Self { renderer }
    }

    /// Returns the document whose pages this renderer draws, as it was read.
    pub fn document(&self) -> &PdfDocument {
        self.renderer.document()
    }

    /// Returns page `page_index` as it is drawn.
    ///
    /// # Errors
    /// Fails when there is no such page.
    pub fn page(&self, page_index: u32) -> WebResult<&PdfPage> {
        let index = usize::try_from(page_index).map_err(|_| Error::ResourceLimit)?;
        Ok(self.renderer.page(index)?)
    }

    /// Draws `page` instead of page `page_index`, or as that page if it was added, from now on.
    ///
    /// # Errors
    /// Fails when the number of the page is not supported.
    pub fn revise_page(&mut self, page_index: u32, page: RevisedPage) -> WebResult<()> {
        let index = usize::try_from(page_index).map_err(|_| Error::ResourceLimit)?;
        self.renderer.revise_page(index, page);
        Ok(())
    }

    /// Reads the objects and lines of text that page `page_index` draws.
    ///
    /// # Errors
    /// Fails when there is no such page or its content cannot be read.
    pub fn content(&self, page_index: u32) -> WebResult<PageContent> {
        let index = usize::try_from(page_index).map_err(|_| Error::ResourceLimit)?;
        let page = self.renderer.page(index)?;
        let stream = self.renderer.content_stream(index)?.unwrap_or_default();
        let resources = page.resources.clone().unwrap_or_default();
        let fonts = self.renderer.font_system();
        Ok(PageContent::read(stream, &resources, fonts))
    }

    /// Finds `query` in the text of page `page_index`, which is not drawn for it.
    ///
    /// # Errors
    /// Fails when there is no such page or its content cannot be read.
    pub fn find_text(&self, page_index: u32, query: &TextQuery) -> WebResult<Vec<TextMatch>> {
        let index = usize::try_from(page_index).map_err(|_| Error::ResourceLimit)?;
        Ok(self.renderer.page_text(index)?.find(query))
    }

    /// Feeds page `page_index` and its parsed content stream into an export [`pdf_export::DocumentReader`].
    ///
    /// # Errors
    /// Fails when there is no such page or its content cannot be read.
    pub fn add_page_to_export(
        &self,
        page_index: u32,
        reader: &mut pdf_export::DocumentReader,
    ) -> WebResult<()> {
        let index = usize::try_from(page_index).map_err(|_| Error::ResourceLimit)?;
        let page = self.renderer.page(index)?;
        let stream = self.renderer.content_stream(index)?;
        reader.add_page(page, stream.as_ref(), self.renderer.font_system());
        Ok(())
    }

    /// Reads the text of page `page_index` as edited so far.
    ///
    /// # Errors
    /// Fails when there is no such page or its content cannot be read.
    pub fn page_text(&self, page_index: u32) -> WebResult<pdf_page_content::PageText> {
        let index = usize::try_from(page_index).map_err(|_| Error::ResourceLimit)?;
        Ok(self.renderer.page_text(index)?)
    }

    /// Finds out whether page `page_index` consists of a scan, and whether it has text.
    ///
    /// # Errors
    /// Fails when there is no such page or its content cannot be read.
    pub fn page_scan(&self, page_index: u32) -> WebResult<PageScan> {
        let index = usize::try_from(page_index).map_err(|_| Error::ResourceLimit)?;
        Ok(self.renderer.page_scan(index)?)
    }

    /// Draws page `page_index` without annotations through `viewport`, which `backend` was created
    /// with, with the optional content that `overlay` shows.
    ///
    /// # Errors
    /// Fails when there is no such page or it cannot be drawn.
    pub fn render_content(
        &self,
        page_index: u32,
        backend: &mut WebCanvasBackend,
        viewport: &WebViewport,
        overlay: &WebAnnotationOverlay,
    ) -> WebResult<()> {
        let index = usize::try_from(page_index).map_err(|_| Error::ResourceLimit)?;
        self.renderer.render_with_text_layout(
            backend,
            index,
            viewport.page(),
            overlay.optional_content(),
        )?;
        Ok(backend.finish_page()?)
    }

    /// The fonts that pages are drawn with.
    pub fn font_system(&self) -> &FontSystem {
        self.renderer.font_system()
    }

    /// The characters on page `page_index`, and in the annotations and fields of `overlay`
    /// painted over it, that no available font can draw.
    ///
    /// # Errors
    /// Fails when there is no such page or its content cannot be read.
    pub fn missing_characters(
        &self,
        page_index: u32,
        overlay: &WebAnnotationOverlay,
    ) -> WebResult<MissingCharacters> {
        let index = usize::try_from(page_index).map_err(|_| Error::ResourceLimit)?;
        let appearances = overlay.painted_appearances(page_index)?;
        Ok(self.renderer.missing_characters(index, &appearances)?)
    }

    /// The fonts that are drawn instead of those that page `page_index`, and the annotations and
    /// fields of `overlay` painted over it, ask for.
    ///
    /// # Errors
    /// Fails when there is no such page or its content cannot be read.
    pub fn substituted_fonts(
        &self,
        page_index: u32,
        overlay: &WebAnnotationOverlay,
    ) -> WebResult<SubstitutedFonts> {
        let index = usize::try_from(page_index).map_err(|_| Error::ResourceLimit)?;
        let appearances = overlay.painted_appearances(page_index)?;
        Ok(self.renderer.substituted_fonts(index, &appearances)?)
    }

    /// Renders page content via PdfRenderer, collects its existing TextGlyph output,
    /// paints the appearances of widgets whose native controls are transparent, and
    /// prepares annotations separately through the supplied overlay layer.
    ///
    /// Uses the shared content-and-text pass; annotation preparation produces native
    /// models only. All passes use the supplied viewport.
    /// Finishes with balanced backend state, retaining no backend borrow in the output.
    /// `page_index` selects both the document page and the Core page in `overlay`.
    /// `content_revision` identifies the text layout independently of annotation edits.
    /// `backend` and `viewport` must describe the same device layout.
    ///
    /// # Errors
    /// Returns backend, PDF interpretation, viewport mismatch, or annotation projection
    /// errors. Failed rendering aborts backend page state without changing Core values.
    pub fn render(
        &self,
        page_index: u32,
        content_revision: u32,
        backend: &mut WebCanvasBackend,
        viewport: &WebViewport,
        overlay: &mut WebAnnotationOverlay,
    ) -> WebResult<WebPageOutput> {
        backend.finish_page()?;
        let device_size = viewport.page().device_size();
        if backend.viewport() != viewport.canvas() {
            return Err(Error::InvalidInput(
                "backend canvas viewport differs from presentation",
            ));
        }
        let result = (|| {
            let index = usize::try_from(page_index).map_err(|_| Error::ResourceLimit)?;
            let text_layout = Arc::new(self.renderer.render_with_text_layout(
                backend,
                index,
                viewport.page(),
                overlay.optional_content(),
            )?);
            self.renderer.render_annotation_appearances(
                backend,
                index,
                viewport.page(),
                overlay.optional_content(),
                &overlay.painted_appearances(page_index)?,
            )?;
            backend.finish_page()?;
            let annotations = overlay.prepare(page_index, viewport)?;
            Ok(WebPageOutput {
                text_layout,
                device_size,
                content_revision,
                annotations,
            })
        })();
        if result.is_err() {
            // Keep the original rendering failure if cleanup also fails.
            let _ = backend.abort_page();
        }
        result
    }

    /// The font text entry `id` on page `page_index` paints its value in, for the host
    /// control that shows the value while it is edited; `None` for other annotations and
    /// for a font a browser program cannot be built from.
    ///
    /// # Errors
    /// Rejects a widget whose bound field is missing, and propagates font building errors.
    pub fn field_font(
        &self,
        overlay: &WebAnnotationOverlay,
        page_index: u32,
        id: AnnotationId,
    ) -> WebResult<Option<FieldFont>> {
        let Some(appearance) = overlay.text_entry(id)? else {
            return Ok(None);
        };
        let index = usize::try_from(page_index).map_err(|_| Error::ResourceLimit)?;
        let Some(program) = self.renderer.field_font_program(index, &appearance)? else {
            return Ok(None);
        };
        let line_height = program.line_height();
        let data = program.into_data();
        let mut hasher = DefaultHasher::new();
        data.hash(&mut hasher);
        Ok(Some(FieldFont {
            family: format!("pdf-field-{:016x}", hasher.finish()),
            data,
            line_height,
        }))
    }

    /// Draws `artwork` of page `page_index` through `viewport`, the artwork layout from
    /// [`WebViewport::for_artwork`] that `backend` was created with.
    ///
    /// # Errors
    /// Returns backend, PDF interpretation, or viewport mismatch errors. Failed rendering
    /// aborts backend page state.
    pub fn render_artwork(
        &self,
        page_index: u32,
        artwork: &PaintedAppearance,
        backend: &mut WebCanvasBackend,
        viewport: &WebViewport,
        overlay: &WebAnnotationOverlay,
    ) -> WebResult<()> {
        if backend.viewport() != viewport.canvas() {
            return Err(Error::InvalidInput(
                "backend canvas viewport differs from artwork",
            ));
        }
        let result = (|| {
            let index = usize::try_from(page_index).map_err(|_| Error::ResourceLimit)?;
            self.renderer.render_annotation_appearances(
                backend,
                index,
                viewport.page(),
                overlay.optional_content(),
                std::slice::from_ref(artwork),
            )?;
            Ok(backend.finish_page()?)
        })();
        if result.is_err() {
            // Keep the original rendering failure if cleanup also fails.
            let _ = backend.abort_page();
        }
        result
    }
}

#[cfg(all(test, target_arch = "wasm32"))]
mod tests {
    use super::*;
    use crate::{WebAnnotationOverlay, WebViewport};
    use pdf_graphics::transform::Transform;
    use pdf_graphics_web::WebCanvasOptions;
    use wasm_bindgen::JsCast;
    fn run(
        bytes: &[u8],
        size: f32,
    ) -> (
        WebPageOutput,
        WebCanvasBackend,
        WebAnnotationOverlay,
        WebPageRenderer,
    ) {
        let document = pdf_document::reader::PdfReader
            .read_from_bytes(bytes.to_vec(), None)
            .unwrap();
        let renderer = WebPageRenderer::new(PdfRenderer::new(document));
        let page = renderer.document().pages.first().unwrap();
        let canvas = web_sys::window()
            .unwrap()
            .document()
            .unwrap()
            .create_element("canvas")
            .unwrap()
            .dyn_into::<web_sys::HtmlCanvasElement>()
            .unwrap();
        let viewport = WebViewport::new(
            page.viewport(None, Size::new(size, size)).unwrap(),
            Size::new(
                num_traits::ToPrimitive::to_u32(&size).unwrap(),
                num_traits::ToPrimitive::to_u32(&size).unwrap(),
            ),
            Transform::identity(),
            1,
        )
        .unwrap();
        let mut backend = WebCanvasBackend::new(
            canvas.into(),
            *viewport.canvas(),
            WebCanvasOptions::default(),
        )
        .unwrap();
        let mut overlay = WebAnnotationOverlay::new(renderer.document()).unwrap();
        let output = renderer
            .render(0, 1, &mut backend, &viewport, &mut overlay)
            .unwrap();
        (output, backend, overlay, renderer)
    }
}
