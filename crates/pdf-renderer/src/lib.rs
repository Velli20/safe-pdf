use pdf_canvas::{
    PageViewport, canvas_backend::CanvasBackend, error::PdfCanvasError, image_cache::ImageCache,
    pdf_canvas::PdfCanvas, recording_canvas::RecordingCanvas,
};
use pdf_content_stream::ContentStream;
use pdf_document::{document::PdfDocument, page::PdfPage, revised_page::RevisedPage};
use pdf_object_reader::{ObjectReadError, dictionary::Dictionary};
use pdf_optional_content::OptionalContentState;
use pdf_page_content::{PageReading, PageScan, PageText};
use pdf_structure::DocumentStructure;
use pdf_text_engine::FontSystem;
use std::{collections::BTreeMap, sync::Arc};
use thiserror::Error;

mod annotation_appearance;
mod document_text_selection;
mod missing_characters;
pub mod page_cache;
mod selected_lines;
pub mod text_selection;
mod variable_text;

pub use document_text_selection::{
    DocumentTextSelection, SelectionBatch, SelectionHighlight, SelectionPoint, SelectionSpan,
    TextSelectionError, TextSelectionResult,
};
pub use page_cache::PageRecordingCache;
pub use selected_lines::SelectedLines;
pub use text_selection::{GlyphBounds, PageTextLayout, TextGlyph, TextHit, TextSelection};

/// A page's drawing commands and selectable text captured in one render pass.
#[derive(Clone)]
pub struct RecordedPage {
    recording: RecordingCanvas,
    text_layout: Arc<PageTextLayout>,
}

impl RecordedPage {
    /// Returns the recorded drawing commands.
    pub fn recording(&self) -> &RecordingCanvas {
        &self.recording
    }

    /// Returns the selectable text layout captured with the drawing commands.
    pub fn text_layout(&self) -> &PageTextLayout {
        &self.text_layout
    }

    /// Shares the text layout with a selection controller without copying glyphs.
    pub fn text_layout_arc(&self) -> Arc<PageTextLayout> {
        Arc::clone(&self.text_layout)
    }

    /// Replays this page onto a concrete backend.
    pub fn replay<B: CanvasBackend>(&self, backend: &mut B) -> Result<(), PdfCanvasError> {
        self.recording.replay(backend)
    }

    /// Consumes this page and returns its drawing commands and text layout.
    pub fn into_parts(self) -> (RecordingCanvas, Arc<PageTextLayout>) {
        (self.recording, self.text_layout)
    }
}

/// Errors that can occur while rendering a PDF document onto a canvas backend.
#[derive(Debug, Error)]
pub enum PdfRendererError {
    #[error("Page not found: {0}")]
    PageNotFound(usize),
    #[error("PDF canvas error: {0}")]
    PdfCanvasError(#[source] pdf_utils::TracedError<pdf_canvas::error::PdfCanvasError>),
    #[error("Failed to read page content stream: {0}")]
    ContentStream(#[from] ObjectReadError),
    #[error("Failed to encode or lay out text: {0}")]
    Text(#[from] pdf_text_engine::TextError),
}

impl From<PdfCanvasError> for PdfRendererError {
    #[track_caller]
    fn from(error: PdfCanvasError) -> Self {
        Self::PdfCanvasError(pdf_utils::TracedError::new(error))
    }
}

impl PdfRendererError {
    /// Returns the backtrace captured when a canvas error entered the renderer.
    pub fn trace(&self) -> Option<&pdf_utils::ErrorTrace> {
        match self {
            Self::PdfCanvasError(error) => Some(error.trace()),
            Self::PageNotFound(_) | Self::ContentStream(_) | Self::Text(_) => None,
        }
    }
}

/// Renders pages of a [`PdfDocument`] onto a user supplied [`CanvasBackend`].
pub struct PdfRenderer {
    document: Arc<PdfDocument>,
    /// The pages drawn instead of those of the document, by their index.
    revised_pages: BTreeMap<usize, RevisedPage>,
    font_system: Arc<FontSystem>,
    /// Image rasters kept between renders, so drawing a page again does not decode
    /// its images again.
    image_cache: Arc<ImageCache>,
}

impl PdfRenderer {
    /// Creates a new renderer over the PDF `document`, which others can share. Call [`PdfRenderer::render`]
    /// with a mutable canvas backend each time a page should be drawn.
    pub fn new(document: impl Into<Arc<PdfDocument>>) -> Self {
        Self::new_with_font_system(document, FontSystem::bundled())
    }

    /// Creates a renderer using a caller-provided shared font system.
    pub fn new_with_font_system(
        document: impl Into<Arc<PdfDocument>>,
        font_system: Arc<FontSystem>,
    ) -> Self {
        Self {
            document: document.into(),
            revised_pages: BTreeMap::new(),
            font_system,
            image_cache: Arc::default(),
        }
    }

    /// Returns the fonts and text layout shared by the pages.
    pub fn font_system(&self) -> &Arc<FontSystem> {
        &self.font_system
    }

    /// Returns the document as it was read, without revised pages.
    pub fn document(&self) -> &Arc<PdfDocument> {
        &self.document
    }

    /// Returns the document after rendering is complete.
    pub fn into_document(self) -> Arc<PdfDocument> {
        self.document
    }

    /// Draws `page` instead of the page at zero-based `page_index` from now on. An index after
    /// those of the document stands for a page added to it.
    ///
    /// Recordings made of the page before, such as those in a [`PageRecordingCache`], are out of
    /// date afterwards.
    pub fn revise_page(&mut self, page_index: usize, page: RevisedPage) {
        self.revised_pages.insert(page_index, page);
    }

    /// Returns the page at `page_index` if it was added to the document.
    fn added_page(&self, page_index: usize) -> Option<&RevisedPage> {
        self.revised_pages
            .get(&page_index)
            .filter(|_| self.document.get_page(page_index).is_none())
    }

    /// Renders page content only; native annotations are presented separately.
    ///
    /// # Parameters
    ///
    /// - `page_index` – Zero-based index of the page to render.
    ///
    /// # Returns
    ///
    /// Returns `Ok(())` if the page was rendered successfully, or an error if the
    /// page could not be found or if an error occurred during rendering.
    pub fn render<B: CanvasBackend>(
        &self,
        canvas_backend: &mut B,
        page_index: usize,
    ) -> Result<(), PdfRendererError> {
        let page = self.page(page_index)?;
        let optional_content = self.default_optional_content();
        {
            let mut canvas =
                PdfCanvas::new(canvas_backend, page, None, Arc::clone(&self.font_system))?
                    .with_image_cache(Arc::clone(&self.image_cache))
                    .with_optional_content(&optional_content);
            if let Some(cs) = self.content_stream(page_index)? {
                canvas.render_content_stream(&cs, None, None, page.resources.clone())?;
            }
        }
        Ok(())
    }

    /// Renders page content and captures selectable text in the same pass, mapping the page
    /// through `viewport`. Annotations are excluded, and content in optional content groups
    /// that are off in `optional_content` is hidden.
    /// Backend lifecycle and any separate annotation pass remain the caller's responsibility.
    pub fn render_with_text_layout<B: CanvasBackend>(
        &self,
        canvas_backend: &mut B,
        page_index: usize,
        viewport: &PageViewport,
        optional_content: &OptionalContentState,
    ) -> Result<PageTextLayout, PdfRendererError> {
        let page = self.page(page_index)?;
        let mut canvas = PdfCanvas::new_with_viewport(
            canvas_backend,
            page,
            viewport,
            Arc::clone(&self.font_system),
        )?
        .with_image_cache(Arc::clone(&self.image_cache))
        .with_text_recording()
        .with_optional_content(optional_content);
        if let Some(cs) = self.content_stream(page_index)? {
            canvas.render_content_stream(&cs, None, None, page.resources.clone())?;
        }
        Ok(PageTextLayout::new(canvas.take_text_glyphs()))
    }

    /// Records page content and text for caching, excluding native annotations.
    ///
    /// Drawing commands and glyph bounds use the requested device dimensions;
    /// replay the result only onto a backend with the same dimensions.
    pub fn render_page_to_recording(
        &self,
        page_index: usize,
        width: f32,
        height: f32,
    ) -> Result<RecordedPage, PdfRendererError> {
        let page = self.page(page_index)?;
        let mut recording = RecordingCanvas::new(width, height);
        let optional_content = self.default_optional_content();
        let glyphs = {
            let mut canvas =
                PdfCanvas::new(&mut recording, page, None, Arc::clone(&self.font_system))?
                    .with_image_cache(Arc::clone(&self.image_cache))
                    .with_text_recording()
                    .with_optional_content(&optional_content);
            if let Some(cs) = self.content_stream(page_index)? {
                canvas.render_content_stream(&cs, None, None, page.resources.clone())?;
            }
            canvas.take_text_glyphs()
        };
        Ok(RecordedPage {
            recording,
            text_layout: Arc::new(PageTextLayout::new(glyphs)),
        })
    }

    /// Returns the visibility the document's default optional content configuration sets.
    pub fn default_optional_content(&self) -> OptionalContentState {
        self.document
            .optional_content
            .as_ref()
            .map(OptionalContentState::from_properties)
            .unwrap_or_default()
    }

    /// Returns the page at zero-based `page_index`, or [`PdfRendererError::PageNotFound`].
    pub fn page(&self, page_index: usize) -> Result<&PdfPage, PdfRendererError> {
        self.revised_pages
            .get(&page_index)
            .map(RevisedPage::page)
            .or_else(|| self.document.get_page(page_index))
            .ok_or(PdfRendererError::PageNotFound(page_index))
    }

    /// Parses the operators of the page at zero-based `page_index`, or returns `None` when it
    /// has no content.
    ///
    /// # Errors
    /// Fails when there is no such page or its content cannot be read.
    pub fn content_stream(
        &self,
        page_index: usize,
    ) -> Result<Option<ContentStream>, PdfRendererError> {
        if let Some(revised) = self.revised_pages.get(&page_index) {
            return Ok(revised.content_stream()?);
        }
        Ok(self.document.content_stream(self.page(page_index)?)?)
    }

    /// Reads the text of the page at zero-based `page_index` for searching it, without drawing
    /// the page. A page without a usable page box has none.
    ///
    /// # Errors
    /// Fails when there is no such page or its content cannot be read.
    pub fn page_text(&self, page_index: usize) -> Result<PageText, PdfRendererError> {
        let page = self.page(page_index)?;
        let content = self.content_stream(page_index)?;
        Ok(PageText::read(page, content.as_ref(), &self.font_system))
    }

    /// Reads the logical structure of the document. What is damaged is left out.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read.
    pub fn structure(&self) -> Result<DocumentStructure, PdfRendererError> {
        let objects = self.document.objects();
        let root = self.document.origin().trailer().dictionary.get(b"Root");
        let catalog = root
            .map(|root| objects.read::<Dictionary>(root))
            .transpose()?;
        let pages = (0..self.document.page_count())
            .filter_map(|index| self.document.get_page(index)?.object_id);
        let pages: Vec<_> = pages.collect();
        let catalog = catalog.unwrap_or_default();
        Ok(DocumentStructure::read(&catalog, &pages, objects))
    }

    /// Reads what the page at zero-based `page_index` says in the order it is read, by
    /// `structure`, that of the document. Annotations drawn by the host are not considered.
    ///
    /// # Errors
    /// Fails when there is no such page or its content cannot be read.
    pub fn page_reading(
        &self,
        page_index: usize,
        structure: &DocumentStructure,
    ) -> Result<PageReading, PdfRendererError> {
        let page = self.page(page_index)?;
        let content = self.content_stream(page_index)?;
        let fonts = &self.font_system;
        Ok(PageReading::read(page, content.as_ref(), structure, fonts))
    }

    /// Finds out whether a page consists of a scan, and whether it has text.
    ///
    /// # Errors
    /// Fails when there is no such page or its content cannot be read.
    pub fn page_scan(&self, page_index: usize) -> Result<PageScan, PdfRendererError> {
        let page = self.page(page_index)?;
        let content = self.content_stream(page_index)?;
        Ok(PageScan::read(page, content.as_ref(), &self.font_system))
    }
}

/// Renders a cached [`RecordedPage`] to a backend, or records the page
/// directly if not cached.
///
/// This is a convenience function that handles the cache lookup and fallback
/// rendering in a single call.
///
/// # Parameters
///
/// - `renderer`: The PDF renderer owning the document containing the page.
/// - `page_index`: Zero-based index of the page to render.
/// - `cache`: The page recording cache.
/// - `backend`: The canvas backend to render to.
///
/// # Returns
///
/// Returns `Ok(())` if rendering was successful.
///
/// # Errors
///
/// Returns an error if the page is not found or if rendering fails.
pub fn render_page_cached<B: CanvasBackend>(
    renderer: &PdfRenderer,
    page_index: usize,
    cache: &mut PageRecordingCache,
    backend: &mut B,
) -> Result<(), PdfRendererError> {
    let width = backend.width();
    let height = backend.height();

    // Check cache first
    if let Some(recording) = cache.get(page_index, width, height) {
        // Replay directly from the cached recording.
        recording.replay(backend)?;
        return Ok(());
    }

    // Cache miss: render to recording canvas
    let recording = renderer.render_page_to_recording(page_index, width, height)?;

    // Replay to the actual backend
    recording.replay(backend)?;

    // Store in cache for next time
    cache.insert(page_index, recording);

    Ok(())
}
