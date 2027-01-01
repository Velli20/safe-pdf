//! PDF operator interpretation and painting orchestration.
use std::{collections::HashMap, sync::Arc};

use crate::canvas_paint_ops::ScaledDashKey;
use crate::canvas_pattern_ops::{PatternKey, TilingCellKey};
use crate::last_entry_cache::LastEntryCache;
use crate::prepared_paint::PatternShader;
use crate::{
    CanvasPath,
    canvas_backend::CanvasBackend,
    canvas_state::{CanvasState, ContentColoring},
    content_stream_render_state::{ContentStreamInvocation, ContentStreamRenderState},
    error::PdfCanvasError,
    recording_canvas::RecordingCanvas,
    text::TextGlyph,
};
use pdf_content_stream::ContentStream;
use pdf_content_stream_operators::path_operators::PathPainting;
use pdf_document::page::PdfPage;
use pdf_font::pdf_font_handle::PdfFontHandle;
use pdf_font::{FontError, FontFaceId, GlyphGeometry, GlyphId, PdfFontSpec, Standard14Font};
use pdf_graphics::{
    AlphaConstant, DashPattern, PathFillType, color::Color, pdf_path::PdfPath, rect::Rect,
    size::Size, transform::Transform,
};
use pdf_optional_content::OptionalContentState;

use crate::image_cache::ImageCache;
use crate::optional_content_filter::{MarkedContentScope, OptionalContentFilter};
use pdf_resources::font_selection::FontSelection;
use pdf_resources::{form::FormXObject, resources::Resources};
use pdf_text_engine::FontSystem;

/// Interprets PDF operators and prepares device-space painting for a borrowed backend.
pub struct PdfCanvas<'a, B: CanvasBackend> {
    /// The path being constructed; empty when no path is open.
    ///
    /// Its verb buffer is reused across paths that end without becoming a clip.
    pub(crate) current_path: PdfPath,
    /// Clip rule requested by `W`/`W*`, applied to the current path once the next
    /// path-painting operator ends it.
    ///
    /// The mark applies even when `W`/`W*` comes before the path is built. If that
    /// operator ends no path, the mark is dropped and the clipping path stays unchanged.
    /// A mark belongs to the content stream that set it: a nested stream starts without
    /// one, and a mark it leaves unused is dropped when it ends.
    pub(crate) pending_clip: Option<PathFillType>,
    /// Glyph outlines, in device space, accumulated by clip-mode text (modes 4–7) and
    /// applied as a clip when the text object ends (`ET`).
    ///
    /// Like the current path, this is text-object state rather than graphics state, so
    /// `q`/`Q` neither copy nor restore it.
    pub(crate) pending_text_clip: Option<PdfPath>,
    /// The drawing backend implementing `CanvasBackend` for rendering operations.
    pub(crate) canvas: &'a mut B,
    /// The PDF page associated with this canvas.
    pub(crate) page: &'a PdfPage,
    /// Shared text engine used to load and lay out font resources.
    pub(crate) font_system: Arc<FontSystem>,
    /// Loaded font handles keyed by the font they were selected as.
    font_cache: HashMap<FontKey, Arc<PdfFontHandle>>,
    /// Decoded image XObjects, shared with nested canvases and, through
    /// [`Self::with_image_cache`], with other renders.
    pub(crate) image_cache: Arc<ImageCache>,
    /// Scalable outlines reused by repeated glyphs during this page render.
    glyph_cache: HashMap<(FontFaceId, GlyphId), Arc<PdfPath>>,
    /// The last shading-pattern shader and its `/BBox` clip.
    pub(crate) shading_shaders: LastEntryCache<PatternKey, PatternShader>,
    /// The last tiling-pattern shader.
    ///
    /// Kept apart from [`Self::shading_shaders`] so that alternating patterns do not
    /// re-record tiling cells.
    pub(crate) tiling_shaders: LastEntryCache<TilingCellKey, PatternShader>,
    /// The last dash pattern scaled into stroke space.
    pub(crate) scaled_dashes: LastEntryCache<ScaledDashKey, Arc<DashPattern>>,
    /// The current graphics state.
    pub(crate) state: CanvasState,
    /// Graphics states saved by `save`, innermost last.
    saved_states: Vec<CanvasState>,
    /// Number of saved states that a restore in the current content stream may not pop below.
    restore_floor: usize,
    /// Content streams being drawn, used to bound nesting and refuse cycles.
    content_stream_render_state: ContentStreamRenderState,
    /// Optional owned buffer for extracted text glyph positions.
    pub(crate) text_glyphs: Option<Vec<TextGlyph>>,
    /// Hides content whose optional content is off; `None` when nothing can be hidden.
    pub(crate) optional_content: Option<OptionalContentFilter<'a>>,
    /// Resources whose fonts `Tf` selects when the current resources lack the name.
    pub(crate) fallback_fonts: Option<Arc<Resources>>,
}

/// The caller's state that a nested content stream sets aside while it draws.
struct ContentStreamFrame {
    /// The stream's admission, released when it ends.
    invocation: ContentStreamInvocation,
    /// Number of saved states when the stream started; the stream ends restored to it.
    saved_depth: usize,
    /// The caller's restore floor.
    outer_restore_floor: usize,
    /// The caller's pending text clip.
    ///
    /// A Type 3 glyph procedure runs inside the caller's text object; its own text
    /// objects must neither clear nor apply the caller's pending text clip.
    outer_text_clip: Option<PdfPath>,
    /// The caller's `W`/`W*` clip mark, which only a path the caller ends may use.
    outer_pending_clip: Option<PathFillType>,
    /// The caller's marked-content nesting; `None` when nothing can be hidden.
    marked_content: Option<MarkedContentScope>,
}

/// Identifies a loaded font in the canvas font cache.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum FontKey {
    /// A resource specification, by its address; the cached handle keeps it alive, so
    /// the address stays unique while the entry exists.
    Resource(*const PdfFontSpec),
    /// A Standard 14 font substituted for a name no resources define.
    Standard14(Standard14Font),
}

impl<'a, B: CanvasBackend> PdfCanvas<'a, B> {
    /// Creates a new `PdfCanvas` for rendering PDF graphics onto a backend surface.
    ///
    /// # Parameters
    ///
    /// - `backend`: The drawing backend implementing `CanvasBackend`.
    /// - `page`: The PDF page to render.
    /// - `bb`: Optional bounding box to override the page's media box.
    ///
    /// # Returns
    ///
    /// A new `PdfCanvas` instance or an error if the page dimensions are invalid.
    pub fn new(
        backend: &'a mut B,
        page: &'a PdfPage,
        bb: Option<&Rect>,
        font_system: Arc<FontSystem>,
    ) -> Result<Self, PdfCanvasError> {
        let viewport = page.viewport(bb, Size::new(backend.width(), backend.height()))?;
        Self::new_with_viewport(backend, page, &viewport, font_system)
    }

    /// Creates a canvas using the page mapping shared with layout and annotations.
    /// Returns an error if the backend has different logical device dimensions.
    pub fn new_with_viewport(
        backend: &'a mut B,
        page: &'a PdfPage,
        viewport: &crate::PageViewport,
        font_system: Arc<FontSystem>,
    ) -> Result<Self, PdfCanvasError> {
        if viewport.device_size() != Size::new(backend.width(), backend.height()) {
            return Err(crate::ViewportError::DeviceSizeMismatch.into());
        }
        let transform = *viewport.page_to_device();

        let state = CanvasState {
            transform,
            pattern_parent_transform: transform,
            ..Default::default()
        };

        Ok(Self {
            current_path: PdfPath::default(),
            pending_clip: None,
            pending_text_clip: None,
            canvas: backend,
            page,
            font_system,
            font_cache: HashMap::new(),
            image_cache: Arc::default(),
            glyph_cache: HashMap::new(),
            shading_shaders: LastEntryCache::default(),
            tiling_shaders: LastEntryCache::default(),
            scaled_dashes: LastEntryCache::default(),
            state,
            saved_states: Vec::new(),
            restore_floor: 0,
            content_stream_render_state: ContentStreamRenderState::default(),
            text_glyphs: None,
            optional_content: None,
            fallback_fonts: None,
        })
    }

    /// Enables collection of selectable glyph metadata during rendering.
    #[must_use]
    pub fn with_text_recording(mut self) -> Self {
        self.text_glyphs = Some(Vec::new());
        self
    }

    /// Draws image XObjects from `cache`, so renders sharing it decode each image once.
    ///
    /// Without a shared cache, each render decodes the images it draws.
    #[must_use]
    pub fn with_image_cache(mut self, cache: Arc<ImageCache>) -> Self {
        self.image_cache = cache;
        self
    }

    /// Hides content in marked-content sequences whose optional content is off in `state`.
    #[must_use]
    pub fn with_optional_content(mut self, state: &'a OptionalContentState) -> Self {
        self.optional_content = Some(OptionalContentFilter::new(state));
        self
    }

    /// Resolves a `Tf` font name the current resources lack in `resources`, as widget
    /// appearances resolve theirs in the interactive form's `/DR`.
    #[must_use]
    pub fn with_fallback_fonts(mut self, resources: Option<Arc<Resources>>) -> Self {
        self.fallback_fonts = resources;
        self
    }

    /// Returns whether the content being drawn paints nothing: an open marked-content
    /// sequence hides it, or it lies under a nonfinite CTM.
    pub(crate) fn content_hidden(&self) -> bool {
        self.state.nonfinite_transform
            || self
                .optional_content
                .as_ref()
                .is_some_and(OptionalContentFilter::is_hidden)
    }

    /// Takes the glyph metadata collected by [`Self::with_text_recording`].
    ///
    /// Returns an empty vector when recording was not enabled.
    pub fn take_text_glyphs(&mut self) -> Vec<TextGlyph> {
        self.text_glyphs.take().unwrap_or_default()
    }

    /// Returns the backend's logical device area, `[0, width] x [0, height]`.
    pub(crate) fn device_rect(&self) -> Rect {
        Rect::new(self.canvas.width(), self.canvas.height())
    }

    /// Returns the device surface mapped back through the CTM into user space, or `None`
    /// when the CTM is singular.
    pub(crate) fn visible_user_rect(&self) -> Option<Rect> {
        self.state
            .transform
            .inverse_map_rect(&self.device_rect())
            .ok()
    }

    /// Runs a form's content stream under `matrix`, clipped to the form's bounds and
    /// drawn with its resources.
    pub(crate) fn render_form(
        &mut self,
        form: &FormXObject,
        matrix: Transform,
    ) -> Result<(), PdfCanvasError> {
        self.render_content_stream(
            &form.content_stream,
            Some(matrix),
            form.attributes.bbox.as_ref(),
            form.resources
                .as_ref()
                .map(|resources| resources.get())
                .transpose()?,
        )
    }

    /// Records a PDF content stream into an offscreen [`RecordingCanvas`].
    ///
    /// This helper is intended for rendering intermediate layers (e.g. pattern tiles or mask
    /// layers) into a temporary surface that will later be consumed by a backend client.
    ///
    /// **Coordinate system**
    ///
    /// Unlike [`PdfCanvas::new`], which flips the Y axis to map PDF user space (origin at
    /// bottom-left) into a typical device space, this method renders into a coordinate system
    /// whose origin is the **top-left** (device-style, like Skia).
    ///
    /// Concretely, the recording is the size of `bbox` mapped through `matrix` and starts in
    /// the stream's content space mapped only by `matrix`, without a Y-axis flip; clipping to
    /// `bbox` is applied by `render_content_stream` after `matrix`.
    ///
    /// This matches the expectation that the consumer of the resulting `RecordingCanvas`
    /// (e.g. a shader/mask client in the backend) also uses a top-left-origin coordinate system.
    ///
    /// # Parameters
    ///
    /// - `content_stream`: The content stream containing the PDF operators to execute.
    /// - `matrix`: Optional additional matrix (applied like a PDF `cm` / XObject `/Matrix`).
    /// - `bbox`: The content-space bounding box that clips the stream and, mapped through
    ///   `matrix`, sizes the recording surface.
    /// - `resources`: Optional resource dictionary for resolving fonts, patterns, etc.
    /// - `cell_color`: Optional initial fill and stroke color, used by uncolored tiling
    ///   patterns whose cell is painted in the color selected with the pattern; the cell's
    ///   own color operators are then ignored.
    ///
    /// # Errors
    ///
    /// Returns [`PdfCanvasError`] if rendering fails or the stream contains unsupported
    /// operations.
    pub(crate) fn record_content_stream(
        &mut self,
        content_stream: &ContentStream,
        matrix: Option<Transform>,
        bbox: &Rect,
        resources: Option<Arc<Resources>>,
        cell_color: Option<Color>,
    ) -> Result<RecordingCanvas, PdfCanvasError> {
        let size = matrix.map_or(*bbox, |matrix| matrix.map_rect(bbox)).size();
        let mut initial_state = CanvasState::default();
        if let Some(color) = cell_color {
            initial_state.paint.set_fill_color(color);
            initial_state.paint.set_stroke_color(color);
            initial_state.coloring = ContentColoring::Uncolored;
        }
        // Render the form's content stream into the mask canvas.
        self.record_nested(size, initial_state, None, |canvas| {
            canvas.render_content_stream(content_stream, matrix, Some(bbox), resources)
        })
    }

    /// Records `paint` on a nested canvas that starts from `initial_state`.
    ///
    /// The nested canvas shares this canvas's caches and active streams, so a cycle
    /// through a nested canvas is still detected. `text_glyphs` is the buffer it collects
    /// selectable text into, handed back to this canvas afterwards.
    pub(crate) fn record_nested(
        &mut self,
        size: Size<f32>,
        initial_state: CanvasState,
        text_glyphs: Option<Vec<TextGlyph>>,
        paint: impl FnOnce(&mut PdfCanvas<'_, RecordingCanvas>) -> Result<(), PdfCanvasError>,
    ) -> Result<RecordingCanvas, PdfCanvasError> {
        let mut recording_canvas = RecordingCanvas::new(size.width, size.height);
        let mut other = PdfCanvas::<RecordingCanvas> {
            current_path: PdfPath::default(),
            pending_clip: None,
            pending_text_clip: None,
            canvas: &mut recording_canvas,
            page: self.page,
            font_system: Arc::clone(&self.font_system),
            font_cache: std::mem::take(&mut self.font_cache),
            image_cache: Arc::clone(&self.image_cache),
            glyph_cache: std::mem::take(&mut self.glyph_cache),
            shading_shaders: LastEntryCache::default(),
            tiling_shaders: LastEntryCache::default(),
            scaled_dashes: LastEntryCache::default(),
            state: initial_state,
            saved_states: Vec::new(),
            restore_floor: 0,
            content_stream_render_state: std::mem::take(&mut self.content_stream_render_state),
            text_glyphs,
            optional_content: self
                .optional_content
                .as_ref()
                .map(OptionalContentFilter::restarted),
            fallback_fonts: self.fallback_fonts.clone(),
        };

        let result = paint(&mut other);
        self.font_cache = other.font_cache;
        self.glyph_cache = other.glyph_cache;
        self.content_stream_render_state = other.content_stream_render_state;
        self.text_glyphs = other.text_glyphs.or_else(|| self.text_glyphs.take());
        result.map(|()| recording_canvas)
    }

    /// Loads the font `name` selects for a content stream drawn with `resources`, as `Tf`
    /// does, with the nested resources of a Type 3 font.
    ///
    /// # Errors
    /// Propagates font loading failures.
    pub fn load_named_font(
        &mut self,
        name: &[u8],
        resources: Option<&Resources>,
    ) -> Result<(Arc<PdfFontHandle>, Option<Arc<Resources>>), PdfCanvasError> {
        match FontSelection::new(name, resources, self.fallback_fonts.as_deref()) {
            FontSelection::Resource { font, resources } => {
                Ok((self.load_pdf_font(&font)?, resources))
            }
            selection @ FontSelection::Standard14(font) => {
                let key = FontKey::Standard14(font);
                Ok((self.load_cached_font(key, || selection.spec())?, None))
            }
        }
    }

    /// Loads a PDF font once for each resource specification used by this canvas.
    pub(crate) fn load_pdf_font(
        &mut self,
        spec: &Arc<PdfFontSpec>,
    ) -> Result<Arc<PdfFontHandle>, PdfCanvasError> {
        let key = FontKey::Resource(Arc::as_ptr(spec));
        self.load_cached_font(key, || Arc::clone(spec))
    }

    /// The cached handle of `key`, loading the specification `spec` returns on a miss.
    fn load_cached_font(
        &mut self,
        key: FontKey,
        spec: impl FnOnce() -> Arc<PdfFontSpec>,
    ) -> Result<Arc<PdfFontHandle>, PdfCanvasError> {
        if let Some(handle) = self.font_cache.get(&key) {
            return Ok(Arc::clone(handle));
        }
        let handle = Arc::new(self.font_system.load_pdf_font(spec())?);
        self.font_cache.insert(key, Arc::clone(&handle));
        Ok(handle)
    }

    /// Returns a page-scoped cached scalable outline.
    pub(crate) fn glyph_outline(
        &mut self,
        face: &dyn pdf_font::FontFace,
        glyph: GlyphId,
    ) -> Result<Arc<PdfPath>, PdfCanvasError> {
        let key = (face.id(), glyph);
        if let Some(outline) = self.glyph_cache.get(&key) {
            return Ok(Arc::clone(outline));
        }
        let geometry = match face.glyph_geometry(glyph) {
            Ok(geometry) => geometry,
            Err(FontError::InvalidProgram { .. }) => None,
            Err(error) => return Err(error.into()),
        };
        let Some(GlyphGeometry::Outline(outline)) = geometry else {
            return Ok(Arc::new(PdfPath::default()));
        };
        let outline = Arc::new(outline);
        self.glyph_cache.insert(key, Arc::clone(&outline));
        Ok(outline)
    }

    /// Borrows the backend for one painting operation with the currently selected mask.
    ///
    /// Callers prepare PDF state before this boundary so the callback needs only the backend.
    pub(crate) fn with_soft_mask(
        &mut self,
        paint: impl FnOnce(&mut B) -> Result<(), PdfCanvasError>,
    ) -> Result<(), PdfCanvasError> {
        // Hidden optional content still updates graphics state, but paints nothing.
        if self.content_hidden() {
            return Ok(());
        }
        match &self.state.soft_mask {
            Some(mask) => self.canvas.with_mask_layer(mask, paint),
            None => paint(self.canvas),
        }
    }

    /// Paints one object through the currently selected mask, then composites it with the
    /// constant `alpha` and the current blend mode.
    ///
    /// Callers skip hidden content before preparing what `paint` draws.
    pub(crate) fn with_group_and_soft_mask(
        &mut self,
        alpha: AlphaConstant,
        paint: impl FnOnce(&mut B) -> Result<(), PdfCanvasError>,
    ) -> Result<(), PdfCanvasError> {
        let mask = self.state.soft_mask.as_ref();
        // The group encloses the mask so that its blend mode meets the real backdrop.
        self.canvas
            .with_group_layer(
                alpha.value(),
                self.state.paint.blend_mode,
                |backend| match mask {
                    Some(mask) => backend.with_mask_layer(mask, paint),
                    None => paint(backend),
                },
            )
    }

    /// Ends the current path: paints it (if `paint` is given), then intersects the clip with
    /// it when `W`/`W*` marked it, and clears the path.
    ///
    /// The marked clip takes effect only after painting, so the painting itself is not
    /// restricted by it.
    ///
    /// # Parameters
    ///
    /// - `paint`: The paint mode and fill rule, or `None` to end the path without painting.
    ///
    /// # Errors
    ///
    /// Returns an error if drawing or clipping fails.
    pub(crate) fn end_path(
        &mut self,
        painting: Option<PathPainting>,
    ) -> Result<(), PdfCanvasError> {
        if painting.is_some_and(|painting| painting.closes) {
            self.current_path.close();
        }
        let pending_clip = self.pending_clip.take();
        if self.current_path.verbs.is_empty() {
            return Ok(());
        }
        let mut path = std::mem::take(&mut self.current_path);
        // Hidden optional content paints nothing, so skip preparing its paint.
        if let Some(painting) = painting
            && !self.content_hidden()
        {
            let device_path = CanvasPath::transformed(&path, self.state.transform);
            self.draw_path(&device_path, painting.mode, painting.fill_rule)?;
        }
        match pending_clip {
            Some(clip_rule) => self.set_clip_path(path, clip_rule),
            None => {
                path.clear();
                self.current_path = path;
                Ok(())
            }
        }
    }

    /// Sets the clipping path for subsequent drawing operations.
    ///
    /// # Parameters
    ///
    /// - `path`: The path to use as the new clipping region.
    /// - `mode`: The fill rule for the clipping path.
    ///
    /// # Errors
    ///
    /// Returns an error if the backend cannot apply the clip.
    pub(crate) fn set_clip_path(
        &mut self,
        path: PdfPath,
        mode: PathFillType,
    ) -> Result<(), PdfCanvasError> {
        // Nothing paints under a nonfinite CTM until the state is restored, and the restore
        // drops any clip set meanwhile, so that clip is never needed.
        if self.state.nonfinite_transform {
            return Ok(());
        }
        let path = CanvasPath::shared(path, self.state.transform);
        self.canvas.set_clip_region(&path, mode)?;
        self.state.clip_path = Some(path);
        Ok(())
    }

    /// Appends a glyph outline, mapped into device space, to the pending text clip accumulator.
    ///
    /// Call this for every glyph rendered with a clip mode (4–7). The accumulated path
    /// is applied as a clip region when the text object ends via `end_text_object`.
    pub(crate) fn add_to_text_clip(&mut self, path: &CanvasPath<'_>) -> Result<(), PdfCanvasError> {
        let clip = self.pending_text_clip.get_or_insert_with(PdfPath::default);
        path.extend_into(clip)?;
        Ok(())
    }

    /// Renders a sequence of PDF content stream operations onto the canvas.
    ///
    /// The stream draws in its own graphics state: its restores cannot pop states saved
    /// by the caller, and states it saved without restoring are restored when it ends.
    /// A stream that would nest too deeply or re-enter itself draws nothing.
    ///
    /// # Parameters
    ///
    /// - `content_stream`: The content stream containing the PDF operators to execute.
    /// - `matrix`: Optional matrix concatenated onto the CTM, like a form's `/Matrix`.
    /// - `bbox`: Optional bounding box, in the stream's space, that clips the rendering.
    /// - `resources`: Optional resource dictionary to use for rendering.
    ///
    /// # Errors
    ///
    /// Returns an error if any operation fails or if the graphics state is invalid.
    pub fn render_content_stream(
        &mut self,
        content_stream: &ContentStream,
        matrix: Option<Transform>,
        bbox: Option<&Rect>,
        resources: Option<Arc<Resources>>,
    ) -> Result<(), PdfCanvasError> {
        // A refused stream is a successful no-op so a cycle or excessive nesting cannot
        // abort the rest of the page.
        let Some(frame) = self.enter_content_stream(content_stream)? else {
            return Ok(());
        };
        let result = self.run_content_stream(content_stream, matrix, bbox, resources);
        let exit_result = self.exit_content_stream(frame);
        result.and(exit_result)
    }

    /// Admits `content_stream` and saves the state its caller gets back when it ends.
    ///
    /// Returns `None` when the stream is refused.
    fn enter_content_stream(
        &mut self,
        content_stream: &ContentStream,
    ) -> Result<Option<ContentStreamFrame>, PdfCanvasError> {
        let Some(invocation) = self.content_stream_render_state.enter(content_stream) else {
            return Ok(None);
        };
        let saved_depth = self.saved_states.len();
        if let Err(error) = self.save() {
            self.content_stream_render_state.exit(invocation);
            return Err(error);
        }
        Ok(Some(ContentStreamFrame {
            invocation,
            saved_depth,
            outer_restore_floor: std::mem::replace(
                &mut self.restore_floor,
                self.saved_states.len(),
            ),
            outer_text_clip: self.pending_text_clip.take(),
            outer_pending_clip: self.pending_clip.take(),
            marked_content: self
                .optional_content
                .as_mut()
                .map(OptionalContentFilter::enter_stream),
        }))
    }

    /// Applies `matrix`, `bbox`, and `resources`, then runs the stream's operators.
    fn run_content_stream(
        &mut self,
        content_stream: &ContentStream,
        matrix: Option<Transform>,
        bbox: Option<&Rect>,
        resources: Option<Arc<Resources>>,
    ) -> Result<(), PdfCanvasError> {
        if let Some(matrix) = matrix {
            // Invoking a form with its /Matrix concatenates it like `cm`: CTM' = CTM * Matrix.
            self.state.concat_transform(&matrix);
        }
        self.state.pattern_parent_transform = self.state.transform;
        if let Some(bbox) = bbox {
            self.set_clip_path(PdfPath::from(bbox), PathFillType::EvenOdd)?;
        }
        if let Some(resources) = resources {
            self.state.resources = resources;
        }
        for op in &content_stream.operators {
            self.apply_operator(op)?;
        }
        Ok(())
    }

    /// Ends the stream `frame` entered, giving the caller back its state, and releases
    /// its admission even when restoring fails.
    fn exit_content_stream(&mut self, frame: ContentStreamFrame) -> Result<(), PdfCanvasError> {
        self.pending_text_clip = frame.outer_text_clip;
        self.pending_clip = frame.outer_pending_clip;
        self.restore_floor = frame.outer_restore_floor;
        if let (Some(filter), Some(scope)) = (&mut self.optional_content, frame.marked_content) {
            filter.exit_stream(scope);
        }
        let result = self.restore_to(frame.saved_depth);
        self.content_stream_render_state.exit(frame.invocation);
        result
    }

    /// Restores saved graphics states until `depth` states remain saved.
    ///
    /// Stops at the first failed restore, which leaves the stack unchanged.
    fn restore_to(&mut self, depth: usize) -> Result<(), PdfCanvasError> {
        while self.saved_states.len() > depth.max(self.restore_floor) {
            self.restore()?;
        }
        Ok(())
    }

    /// Saves the entire current graphics state onto a stack.
    ///
    /// This includes the current transformation matrix, colors, line styles, and clipping path.
    /// A corresponding call to `restore` is required to pop the state from the stack.
    pub(crate) fn save(&mut self) -> Result<(), PdfCanvasError> {
        self.canvas.save()?;
        self.saved_states.push(self.state.clone());
        Ok(())
    }

    /// Restores the most recently saved graphics state from the stack.
    ///
    /// If the restored state included a clipping path, the clipping path is reset on the backend.
    pub(crate) fn restore(&mut self) -> Result<(), PdfCanvasError> {
        // Ignore unmatched restores: they may not pop the initial state, which has
        // no backend `save()`, nor states saved by the caller of the current
        // content stream. This keeps the canvas and backend stacks in sync.
        if self.saved_states.len() <= self.restore_floor {
            return Ok(());
        }

        // At this point the top state was saved within the current stream,
        // so popping is safe and has a matching backend `save()`.
        self.canvas.restore()?;
        if let Some(state) = self.saved_states.pop() {
            self.state = state;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use pdf_document::page::PdfPage;
    use pdf_document::page_geometry::PageGeometry;
    use pdf_text_engine::FontSystem;

    use super::PdfCanvas;
    use crate::recording_canvas::RecordingCanvas;

    /// Creates a minimal page fixture for graphics-state tests.
    fn page() -> PdfPage {
        PdfPage {
            object_id: None,
            contents: None,
            annotations: None,
            geometry: PageGeometry::default(),
            resources: None,
        }
    }

    #[test]
    /// Verifies that set dash pattern updates current state.
    fn set_dash_pattern_updates_current_state() {
        let page = page();
        let mut backend = RecordingCanvas::new(100.0, 100.0);
        let mut canvas = PdfCanvas::new(&mut backend, &page, None, FontSystem::bundled())
            .expect("canvas should build");

        canvas
            .set_dash_pattern(&[4.0, 2.0], 1.0)
            .expect("dash pattern should be valid");

        let dash_pattern = canvas
            .state
            .paint
            .line
            .dash
            .as_ref()
            .expect("dash pattern should be stored");
        assert_eq!(dash_pattern.intervals, vec![4.0, 2.0]);
        assert_eq!(dash_pattern.phase, 1.0);
    }

    #[test]
    /// Verifies that empty dash pattern clears current state.
    fn empty_dash_pattern_clears_current_state() {
        let page = page();
        let mut backend = RecordingCanvas::new(100.0, 100.0);
        let mut canvas = PdfCanvas::new(&mut backend, &page, None, FontSystem::bundled())
            .expect("canvas should build");

        canvas
            .set_dash_pattern(&[4.0, 2.0], 1.0)
            .expect("dash pattern should be valid");
        canvas
            .set_dash_pattern(&[], 3.0)
            .expect("empty dash pattern should be valid");

        assert!(canvas.state.paint.line.dash.is_none());
    }

    #[test]
    /// Verifies that invalid dash pattern does not mutate current state.
    fn invalid_dash_pattern_does_not_mutate_current_state() {
        let page = page();
        let mut backend = RecordingCanvas::new(100.0, 100.0);
        let mut canvas = PdfCanvas::new(&mut backend, &page, None, FontSystem::bundled())
            .expect("canvas should build");

        canvas
            .set_dash_pattern(&[4.0, 2.0], 1.0)
            .expect("dash pattern should be valid");
        let result = canvas.set_dash_pattern(&[0.0, 0.0], 0.0);

        assert!(result.is_err());
        let dash_pattern = canvas
            .state
            .paint
            .line
            .dash
            .as_ref()
            .expect("previous dash pattern should remain");
        assert_eq!(dash_pattern.intervals, vec![4.0, 2.0]);
        assert_eq!(dash_pattern.phase, 1.0);
    }

    #[test]
    /// Verifies that a `W` issued before the path is built clips to the path ended by `n`.
    fn clip_before_path_construction_clips_to_ended_path() {
        use pdf_content_stream_operators::variants::PdfOperatorVariant;

        let page = page();
        let mut backend = RecordingCanvas::new(100.0, 100.0);
        let mut canvas = PdfCanvas::new(&mut backend, &page, None, FontSystem::bundled())
            .expect("canvas should build");

        let operators = [
            PdfOperatorVariant::ClipNonZero,
            PdfOperatorVariant::MoveTo { x: 40.0, y: 20.0 },
            PdfOperatorVariant::LineTo { x: 160.0, y: 20.0 },
            PdfOperatorVariant::LineTo { x: 160.0, y: 80.0 },
            PdfOperatorVariant::LineTo { x: 40.0, y: 80.0 },
            PdfOperatorVariant::ClosePath,
            PdfOperatorVariant::EndPath,
        ];
        for operator in &operators {
            canvas
                .apply_operator(operator)
                .expect("operator should apply");
        }

        assert!(canvas.state.clip_path.is_some());
    }

    #[test]
    /// Verifies that a `W` a nested stream leaves without a path does not clip the
    /// caller's next painted path.
    fn clip_mark_left_by_nested_stream_does_not_clip_caller() {
        use pdf_content_stream::ContentStream;
        use pdf_content_stream_operators::variants::PdfOperatorVariant;

        let page = page();
        let mut backend = RecordingCanvas::new(100.0, 100.0);
        let mut canvas = PdfCanvas::new(&mut backend, &page, None, FontSystem::bundled())
            .expect("canvas should build");

        let form = ContentStream {
            operators: vec![PdfOperatorVariant::ClipNonZero],
        };
        canvas
            .render_content_stream(&form, None, None, None)
            .expect("nested stream should render");
        let operators = [
            PdfOperatorVariant::Rectangle {
                x: 10.0,
                y: 10.0,
                width: 50.0,
                height: 50.0,
            },
            PdfOperatorVariant::FillPathNonZero,
        ];
        for operator in &operators {
            canvas
                .apply_operator(operator)
                .expect("operator should apply");
        }

        assert!(canvas.state.clip_path.is_none());
    }

    #[test]
    /// Verifies that an inline image with no sample data paints nothing.
    fn empty_inline_image_paints_nothing() {
        use pdf_object_reader::{
            Dictionary, EmptySource, ObjectReader, StreamObject, object_variant::ObjectVariant,
            pdf_string::PdfString, string_kind::StringKind,
        };
        let dictionary = Dictionary::from_entries([
            (b"Width".as_slice(), ObjectVariant::Integer(60)),
            (b"Height".as_slice(), ObjectVariant::Integer(1)),
            (b"BitsPerComponent".as_slice(), ObjectVariant::Integer(8)),
            (
                b"ColorSpace".as_slice(),
                PdfString::from(b"DeviceRGB", StringKind::Name),
            ),
        ]);
        let stream = StreamObject::new(0, 0, dictionary, Vec::new());
        let image: pdf_image::PdfImage = ObjectReader::new(EmptySource)
            .read(&ObjectVariant::Stream(stream))
            .expect("image metadata should read");
        let page = page();
        let mut backend = RecordingCanvas::new(100.0, 100.0);
        let mut canvas = PdfCanvas::new(&mut backend, &page, None, FontSystem::bundled())
            .expect("canvas should build");

        canvas
            .paint_inline_image(&pdf_image::InlineImage::Ready(image))
            .expect("empty inline image should be skipped");
        drop(canvas);
        assert_eq!(backend.replay_cost(), 0);
    }

    #[test]
    /// Verifies that a tiling pattern with an empty cell and zero steps paints nothing.
    fn degenerate_tiling_pattern_paints_nothing() {
        use pdf_content_stream_operators::variants::PdfOperatorVariant;
        use pdf_object_reader::{
            Dictionary, EmptySource, ObjectReader, StreamObject, object_variant::ObjectVariant,
        };
        use pdf_resources::pattern::Pattern;

        let dictionary = Dictionary::from_entries([
            (b"PatternType".as_slice(), ObjectVariant::Integer(1)),
            (b"PaintType".as_slice(), ObjectVariant::Integer(2)),
            (b"TilingType".as_slice(), ObjectVariant::Integer(3)),
            (
                b"BBox".as_slice(),
                ObjectVariant::Array(vec![ObjectVariant::Integer(0); 4].into()),
            ),
            (b"XStep".as_slice(), ObjectVariant::Integer(0)),
            (b"YStep".as_slice(), ObjectVariant::Integer(0)),
        ]);
        let stream = StreamObject::new(0, 0, dictionary, b"q Q".to_vec());
        let pattern: Pattern = ObjectReader::new(EmptySource)
            .read(&ObjectVariant::Stream(stream))
            .expect("pattern should read");
        let page = page();
        let mut backend = RecordingCanvas::new(100.0, 100.0);
        let mut canvas = PdfCanvas::new(&mut backend, &page, None, FontSystem::bundled())
            .expect("canvas should build");
        canvas.state.fill.pattern = Some(std::sync::Arc::new(pattern));

        let operators = [
            PdfOperatorVariant::Rectangle {
                x: 10.0,
                y: 10.0,
                width: 50.0,
                height: 50.0,
            },
            PdfOperatorVariant::FillPathNonZero,
        ];
        for operator in &operators {
            canvas
                .apply_operator(operator)
                .expect("operator should apply");
        }
        drop(canvas);
        assert_eq!(backend.replay_cost(), 0);
    }

    #[test]
    /// Verifies that `Do` finds an XObject the current resources lack in the page's.
    fn xobject_missing_from_current_resources_resolves_through_page() {
        use pdf_content_stream_operators::variants::PdfOperatorVariant;
        use pdf_object_reader::{
            Dictionary, EmptySource, ObjectReader, StreamObject, object_variant::ObjectVariant,
            pdf_name::PdfName,
        };
        use pdf_resources::resources::Resources;
        use std::sync::Arc;

        let form = Dictionary::from_entries([
            (
                b"Subtype".as_slice(),
                ObjectVariant::name_from_bytes(b"Form"),
            ),
            (
                b"BBox".as_slice(),
                ObjectVariant::Array(vec![ObjectVariant::Integer(10); 4].into()),
            ),
        ]);
        let xobjects = Dictionary::from_entries([(
            b"X".as_slice(),
            ObjectVariant::Stream(StreamObject::new(1, 0, form, Vec::new())),
        )]);
        let reader = ObjectReader::new(EmptySource);
        let page_resources: Resources = reader
            .read(&ObjectVariant::Dictionary(Dictionary::from_entries([(
                b"XObject".as_slice(),
                ObjectVariant::Dictionary(xobjects),
            )])))
            .expect("page resources should read");
        let page = PdfPage {
            object_id: None,
            resources: Some(Arc::new(page_resources)),
            ..page()
        };
        let mut backend = RecordingCanvas::new(100.0, 100.0);
        let mut canvas = PdfCanvas::new(&mut backend, &page, None, FontSystem::bundled())
            .expect("canvas should build");
        canvas.state.resources = Arc::default();

        canvas
            .apply_operator(&PdfOperatorVariant::InvokeXObject {
                name: PdfName::from_bytes(b"X"),
            })
            .expect("the page's XObject should be drawn");
    }

    #[test]
    /// Verifies that text shown before any font is selected is skipped instead of failing.
    fn text_without_font_is_skipped() {
        use pdf_content_stream_operators::PdfTextItem;
        use pdf_graphics::transform::Transform;

        let page = page();
        let mut backend = RecordingCanvas::new(100.0, 100.0);
        let mut canvas = PdfCanvas::new(&mut backend, &page, None, FontSystem::bundled())
            .expect("canvas should build");

        canvas
            .render_text_items(&[
                PdfTextItem::Adjustment(-3092.0),
                PdfTextItem::Text(b"R".into()),
            ])
            .expect("text without a font should be skipped");

        assert_eq!(
            canvas.state.text_state.text.position.matrix,
            Transform::identity()
        );
    }
}
