//! A small document owner demonstrating the browser crate's host-facing APIs.
use bytes::Bytes;
use pdf_annotation_core::{ActionTrigger, models::AnnotationId};
use pdf_document::{document::PdfDocument, reader::PdfReader};
use pdf_graphics::{size::Size, transform::Transform};
use pdf_graphics_web::{WebCanvasBackend, WebCanvasOptions};
use pdf_renderer::{DocumentTextSelection, PdfRenderer};
use pdf_web::{
    EditSession, FieldFont, WebAnnotationOverlay, WebContentCommand, WebPageRenderer, WebViewport,
    edit_session::{EditedVersion, SavedDocument},
    interop::{
        WebAnnotationEvent, WebAnnotationSnapshot, WebSelectionBatch, WebSelectionController,
    },
};
use std::{collections::BTreeMap, sync::Arc};
use wasm_bindgen::prelude::*;

/// The font a text entry's value is edited in, registered by the host as a `FontFace`.
#[wasm_bindgen]
pub struct WebFieldFont(FieldFont);

#[wasm_bindgen]
impl WebFieldFont {
    /// A family name unique to the program; entries sharing it share one face.
    #[wasm_bindgen(getter)]
    pub fn family(&self) -> String {
        self.0.family.clone()
    }

    /// The font program bytes.
    #[wasm_bindgen(getter)]
    pub fn data(&self) -> Vec<u8> {
        self.0.data.clone()
    }

    /// The distance between baselines, in ems, the value is painted with.
    #[wasm_bindgen(getter)]
    pub fn line_height(&self) -> f32 {
        self.0.line_height
    }
}

/// Browser example's renderer-owned document, layouts and overlay resources.
#[wasm_bindgen]
pub struct WebDocument {
    renderer: WebPageRenderer,
    overlay: WebAnnotationOverlay,
    selection: WebSelectionController,
    viewports: BTreeMap<u32, WebViewport>,
    content_revision: u32,
    viewport_revision: u32,
    edits: EditSession,
    /// The document as it was opened, once another version is shown. The annotations keep using
    /// its resources.
    original: Option<PdfDocument>,
}

/// A document written to memory.
#[wasm_bindgen]
pub struct WebSavedDocument(SavedDocument);

#[wasm_bindgen]
impl WebSavedDocument {
    /// Takes the bytes of the file.
    pub fn take_file(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.0.file)
    }

    /// Whether removed content can be recovered from the file, as it can when an encrypted
    /// document is updated.
    #[wasm_bindgen(getter)]
    pub fn keeps_removed_content(&self) -> bool {
        self.0.keeps_removed_content
    }
}

#[wasm_bindgen]
impl WebDocument {
    /// Parses user-provided bytes entirely within WebAssembly, decrypting them with
    /// `password` when given.
    #[wasm_bindgen(constructor)]
    pub fn new(bytes: Vec<u8>, password: Option<String>) -> Result<WebDocument, JsValue> {
        let bytes = Bytes::from(bytes);
        let password = password.map(String::into_bytes);
        let document = PdfReader
            .read_from_bytes(bytes.clone(), password.as_deref())
            .map_err(error)?;
        let count = u32::try_from(document.pages.len()).map_err(error)?;
        let overlay = WebAnnotationOverlay::new(&document).map_err(error)?;
        let fonts = pdf_text_engine::FontSystem::bundled();
        Ok(Self {
            edits: EditSession::new(bytes, password, Arc::clone(&fonts), &overlay),
            original: None,
            renderer: WebPageRenderer::new(PdfRenderer::new_with_font_system(document, fonts)),
            overlay,
            selection: WebSelectionController::from_selection(DocumentTextSelection::new(count)),
            viewports: BTreeMap::new(),
            content_revision: 1,
            viewport_revision: 0,
        })
    }

    /// Number of pages in this document.
    pub fn page_count(&self) -> Result<u32, JsValue> {
        u32::try_from(self.renderer.document().pages.len()).map_err(error)
    }

    /// Returns the displayed page dimensions in points, honoring CropBox and `/Rotate`.
    pub fn page_size(&self, page: u32) -> Result<Vec<f32>, JsValue> {
        self.page(page)?
            .page_size()
            .map(|size| vec![size.width, size.height])
            .ok_or_else(|| error(pdf_canvas::ViewportError::Bounds))
    }

    fn page(&self, page: u32) -> Result<&pdf_document::page::PdfPage, JsValue> {
        page_of(self.renderer.document(), page)
    }

    /// Renders page pixels and returns independently prepared annotation models.
    pub fn render(
        &mut self,
        page_index: u32,
        canvas: web_sys::HtmlCanvasElement,
        zoom: f32,
        dpr: f32,
        rotation: u32,
    ) -> Result<WebAnnotationSnapshot, JsValue> {
        let revision = self.next_viewport_revision()?;
        let page = page_of(self.renderer.document(), page_index)?;
        let viewport = WebViewport::for_page(page, zoom, dpr, rotation, revision).map_err(error)?;
        self.render_viewport(page_index, canvas, viewport)
    }

    /// Renders the page again through its mounted viewport, so canvas-painted widget
    /// appearances follow committed edits. Keeps the viewport revision, leaving drafts
    /// in other controls current.
    pub fn repaint(
        &mut self,
        page_index: u32,
        canvas: web_sys::HtmlCanvasElement,
    ) -> Result<WebAnnotationSnapshot, JsValue> {
        let viewport = self
            .viewports
            .get(&page_index)
            .cloned()
            .ok_or_else(|| error("unmounted page"))?;
        self.render_viewport(page_index, canvas, viewport)
    }

    /// Paints the widget `annotation` (a Core id) held down, or releases the
    /// pressed widget when `None`, and repaints `page_index`.
    pub fn press(
        &mut self,
        page_index: u32,
        canvas: web_sys::HtmlCanvasElement,
        annotation: Option<u32>,
    ) -> Result<WebAnnotationSnapshot, JsValue> {
        self.overlay.set_pressed(annotation.map(AnnotationId));
        self.repaint(page_index, canvas)
    }

    /// Returns the font the text entry `annotation` (a Core id) on `page_index`
    /// paints its value in, or `undefined` when no browser font can be built for it.
    pub fn field_font(
        &self,
        page_index: u32,
        annotation: u32,
    ) -> Result<Option<WebFieldFont>, JsValue> {
        let id = AnnotationId(annotation);
        Ok(self
            .renderer
            .field_font(&self.overlay, page_index, id)
            .map_err(error)?
            .map(WebFieldFont))
    }

    /// Marks the text entry `annotation` (a Core id) as being edited, or ends
    /// editing when `None`, and repaints `page_index`: the edited entry is painted
    /// without its value, which its control shows instead.
    pub fn edit(
        &mut self,
        page_index: u32,
        canvas: web_sys::HtmlCanvasElement,
        annotation: Option<u32>,
    ) -> Result<WebAnnotationSnapshot, JsValue> {
        self.overlay.set_editing(annotation.map(AnnotationId));
        self.repaint(page_index, canvas)
    }

    /// Draws the source artwork of `annotation` (a Core id) into `canvas`, sized
    /// to the annotation's local box at its mounted page's pixel density. The host shows
    /// the canvas inside the annotation, so the artwork moves with it while dragged.
    /// Leaves `canvas` untouched when the annotation has no artwork.
    pub fn render_artwork(
        &self,
        page_index: u32,
        annotation: u32,
        canvas: web_sys::HtmlCanvasElement,
    ) -> Result<(), JsValue> {
        let id = AnnotationId(annotation);
        let Some(artwork) = self.overlay.artwork(id) else {
            return Ok(());
        };
        let viewport = self
            .viewports
            .get(&page_index)
            .ok_or_else(|| error("unmounted page"))?
            .for_artwork(&artwork.rect)
            .map_err(error)?;
        let mut backend =
            WebCanvasBackend::new(canvas, *viewport.canvas(), WebCanvasOptions::default())
                .map_err(error)?;
        self.renderer
            .render_artwork(page_index, &artwork, &mut backend, &viewport, &self.overlay)
            .map_err(error)
    }

    /// Renders the page fitted to exactly `width` x `height` canvas pixels, one CSS pixel
    /// each, unrotated; the annotations are placed in the same pixels.
    pub fn render_fitted(
        &mut self,
        page_index: u32,
        canvas: web_sys::HtmlCanvasElement,
        width: u32,
        height: u32,
    ) -> Result<WebAnnotationSnapshot, JsValue> {
        let revision = self.next_viewport_revision()?;
        let page = page_of(self.renderer.document(), page_index)?;
        let device = Size::new(
            num_traits::ToPrimitive::to_f32(&width).ok_or_else(|| error("canvas width"))?,
            num_traits::ToPrimitive::to_f32(&height).ok_or_else(|| error("canvas height"))?,
        );
        let viewport = WebViewport::new(
            page.viewport(None, device).map_err(error)?,
            Size::new(width, height),
            Transform::identity(),
            revision,
        )
        .map_err(error)?;
        self.render_viewport(page_index, canvas, viewport)
    }

    /// Finds a glyph from container-local CSS coordinates.
    pub fn hit_test(&self, page: u32, x: f32, y: f32) -> Result<Vec<u32>, JsValue> {
        let viewport = self
            .viewports
            .get(&page)
            .ok_or_else(|| error("page is not mounted"))?;
        let p = viewport
            .pointer_to_device(pdf_graphics::point::Point::new(x, y))
            .map_err(error)?;
        self.selection.hit_test(page, p.x, p.y)
    }

    /// Converts a container CSS drag displacement into page units for a mounted page.
    pub fn page_delta(&self, page: u32, dx: f64, dy: f64) -> Result<Vec<f64>, JsValue> {
        self.viewports
            .get(&page)
            .ok_or_else(|| error("page is not mounted"))?
            .css_delta_to_page(dx, dy)
            .map(|delta| delta.to_vec())
            .map_err(error)
    }

    /// Updates the selection from two endpoint triples, or clears it with an empty array.
    pub fn select(&mut self, endpoints: Vec<u32>) -> Result<u32, JsValue> {
        self.selection.select(endpoints)
    }

    /// Returns changed highlight batches for visible pages.
    pub fn selection_updates(
        &self,
        visible: Vec<u32>,
        since: Option<u32>,
    ) -> Result<Vec<WebSelectionBatch>, JsValue> {
        self.selection.updates(visible, since)
    }

    /// Returns selected Unicode text without rendering or extraction.
    pub fn selected_text(&self) -> Result<String, JsValue> {
        self.selection.selected_text()
    }

    /// Returns fresh annotations without rendering page pixels or extracting text.
    pub fn annotations(&mut self, page_index: u32) -> Result<WebAnnotationSnapshot, JsValue> {
        let viewport = self
            .viewports
            .get(&page_index)
            .ok_or_else(|| error("unmounted page"))?;
        let prepared = self.overlay.prepared(page_index, viewport).map_err(error)?;
        Ok(WebAnnotationSnapshot::from_snapshot(prepared))
    }

    /// Commits one validated Core command and returns its event and affected pages as JSON.
    /// Returns a JavaScript error on stale context or rejected edits; accepted edits
    /// remain committed even if a subsequent annotations() projection fails.
    pub fn accept_event(&mut self, event: WebAnnotationEvent) -> Result<String, JsValue> {
        let event = event.into_event();
        let page = event.target.as_ref().map(|t| t.page);
        let viewport = page.and_then(|p| self.viewports.get(&p));
        let bounds = page
            .and_then(|p| usize::try_from(p).ok())
            .and_then(|p| self.renderer.document().pages.get(p))
            .and_then(|p| p.crop_box.or(p.media_box))
            .map(|r| r.normalized());
        let receipt = self
            .overlay
            .accept_event(event, viewport, bounds)
            .map_err(error)?;
        serde_json::to_string(&receipt).map_err(error)
    }

    /// Dispatches a JSON Core command, including programmatic creation and deletion.
    /// The envelope requires expected_revision; omit target for programmatic edits.
    /// Returns a committed receipt or a JavaScript decoding/validation error.
    pub fn dispatch_command(&mut self, json: &str) -> Result<String, JsValue> {
        self.accept_event(WebAnnotationEvent::new(json)?)
    }

    /// Runs the action `trigger` (a JSON `ActionTrigger` string) selects on
    /// `annotation` (a Core id), returning the `ActionReceipt` as JSON: the
    /// pages the host must request again and the actions it performs itself.
    pub fn perform_action(&mut self, annotation: u32, trigger: &str) -> Result<String, JsValue> {
        let id = AnnotationId(annotation);
        let trigger: ActionTrigger = serde_json::from_str(trigger).map_err(error)?;
        let receipt = self.overlay.perform_action(id, trigger).map_err(error)?;
        serde_json::to_string(&receipt).map_err(error)
    }

    /// Returns import failures without preventing valid annotations from being edited.
    /// Returns a JavaScript error only if diagnostic serialization fails.
    pub fn annotation_diagnostics(&self) -> Result<String, JsValue> {
        self.overlay.diagnostics_json().map_err(error)
    }

    /// Current Core revision, independent of mounted DOM.
    pub fn annotation_revision(&self) -> u32 {
        self.overlay.revision()
    }

    /// Returns what can be changed on a mounted page as a JSON array of `ContentItem` values,
    /// placed in device coordinates. They are valid until the page changes.
    pub fn content_items(&self, page_index: u32) -> Result<String, JsValue> {
        let viewport = self.viewport(page_index)?;
        let items = self
            .renderer
            .content_items(page_index, viewport)
            .map_err(error)?;
        serde_json::to_string(&items).map_err(error)
    }

    /// Changes the content of a mounted page as the JSON `WebContentCommand` says. The host
    /// renders the page again afterwards. A failed change has no effect.
    pub fn change_content(&mut self, page_index: u32, command: &str) -> Result<(), JsValue> {
        let command = WebContentCommand::from_json(command).map_err(error)?;
        let page_to_device = *self.viewport(page_index)?.page().page_to_device();
        let version = self
            .edits
            .apply(page_index, command, &page_to_device)
            .map_err(error)?;
        self.show(version)?;
        Ok(())
    }

    /// Draws a JPEG or JPEG 2000 file in the place of an image, given by its object identity.
    pub fn replace_image(
        &mut self,
        page_index: u32,
        object: usize,
        file: Vec<u8>,
    ) -> Result<(), JsValue> {
        let version = self
            .edits
            .replace_image(page_index, object, file)
            .map_err(error)?;
        self.show(version)?;
        Ok(())
    }

    /// Whether a change to page content can be undone.
    pub fn can_undo(&self) -> bool {
        self.edits.can_undo()
    }

    /// Whether an undone change can be made again.
    pub fn can_redo(&self) -> bool {
        self.edits.can_redo()
    }

    /// Undoes the last change to page content, and returns the page that changed.
    pub fn undo(&mut self) -> Result<Option<u32>, JsValue> {
        let version = self.edits.undo().map_err(error)?;
        version.map(|version| self.show(version)).transpose()
    }

    /// Makes the change again that was undone last, and returns the page that changed.
    pub fn redo(&mut self) -> Result<Option<u32>, JsValue> {
        let version = self.edits.redo().map_err(error)?;
        version.map(|version| self.show(version)).transpose()
    }

    /// Writes the document with all changes, including those to annotations and fields.
    pub fn save(&self) -> Result<WebSavedDocument, JsValue> {
        self.edits
            .save(&self.overlay)
            .map(WebSavedDocument)
            .map_err(error)
    }

    /// Evicts a page's browser assets and extracted layout.
    pub fn evict_page(&mut self, page: u32) -> Result<(), JsValue> {
        self.overlay.remove_page(page);
        self.selection.evict_page(page)?;
        self.viewports.remove(&page);
        Ok(())
    }
}

impl WebDocument {
    /// Shows another version of the document, and returns the page that differs.
    fn show(&mut self, version: EditedVersion) -> Result<u32, JsValue> {
        self.content_revision = self
            .content_revision
            .checked_add(1)
            .ok_or_else(|| error("content revision overflow"))?;
        let previous = self.renderer.replace_document(version.document);
        self.original.get_or_insert(previous);
        Ok(version.page)
    }

    /// The viewport of a mounted page.
    fn viewport(&self, page_index: u32) -> Result<&WebViewport, JsValue> {
        self.viewports
            .get(&page_index)
            .ok_or_else(|| error("unmounted page"))
    }

    /// Advances the viewport revision that tags annotation snapshots.
    fn next_viewport_revision(&mut self) -> Result<u32, JsValue> {
        self.viewport_revision = self
            .viewport_revision
            .checked_add(1)
            .ok_or_else(|| error("viewport revision overflow"))?;
        Ok(self.viewport_revision)
    }

    /// Renders page pixels through `viewport` and returns its prepared annotations.
    fn render_viewport(
        &mut self,
        page_index: u32,
        canvas: web_sys::HtmlCanvasElement,
        viewport: WebViewport,
    ) -> Result<WebAnnotationSnapshot, JsValue> {
        let size = viewport.page().device_size();
        let mut backend =
            WebCanvasBackend::new(canvas, *viewport.canvas(), WebCanvasOptions::default())
                .map_err(error)?;
        let output = self
            .renderer
            .render(
                page_index,
                self.content_revision,
                &mut backend,
                &viewport,
                &mut self.overlay,
            )
            .map_err(error)?;
        let installed = self
            .selection
            .installed_revision(page_index)
            .map_err(error)?;
        if installed != Some(self.content_revision) {
            self.selection
                .install_layout(
                    page_index,
                    self.content_revision,
                    size,
                    Arc::clone(&output.text_layout),
                )
                .map_err(error)?;
        }
        self.viewports.insert(page_index, viewport);
        Ok(WebAnnotationSnapshot::from_snapshot(output.annotations))
    }
}

/// Borrows one page so rendering can hold it alongside mutable overlay state.
fn page_of(document: &PdfDocument, page: u32) -> Result<&pdf_document::page::PdfPage, JsValue> {
    document
        .pages
        .get(usize::try_from(page).map_err(error)?)
        .ok_or_else(|| error("unknown page"))
}

/// Converts a rendering diagnostic into the JavaScript exception boundary.
fn error(value: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&value.to_string())
}
