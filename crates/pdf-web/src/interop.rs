//! Concrete WASM exports; generic engine traits and borrowed PDF inputs stay in Rust.

use crate::{
    annotation_overlay::PreparedAnnotationOverlay,
    edit_session::SavedDocument,
    error::{WebError, WebResult},
    page_renderer::FieldFont,
    redaction::RedactedDocument,
};
use pdf_annotation_core::AnnotationCommandRequest;
use pdf_graphics::size::Size;
use pdf_renderer::{
    DocumentTextSelection, PageTextLayout, SelectedLines, SelectionBatch, SelectionPoint,
    SelectionSpan,
};
use std::sync::Arc;
use wasm_bindgen::prelude::*;

/// Owned JS-facing annotation snapshot; host components own DOM, events, and object URLs.
#[wasm_bindgen]
pub struct WebAnnotationSnapshot {
    snapshot: PreparedAnnotationOverlay,
}

impl WebAnnotationSnapshot {
    /// Converts prepared Rust output into the concrete browser export wrapper.
    pub fn from_snapshot(snapshot: PreparedAnnotationOverlay) -> Self {
        Self { snapshot }
    }
}

#[wasm_bindgen]
impl WebAnnotationSnapshot {
    /// Returns the owning document page index.
    pub fn page(&self) -> u32 {
        self.snapshot.page_index()
    }

    /// Orders complete snapshots, including annotation removals and visibility changes.
    pub fn content_revision(&self) -> u32 {
        self.snapshot.content_revision()
    }

    /// Allows the host to discard snapshots with obsolete positioning.
    pub fn viewport_revision(&self) -> u32 {
        self.snapshot.viewport_revision()
    }

    /// Exports one JSON array of `WebAnnotationEntry` values. Each entry carries its
    /// identity, subtype, decoded text, device bounds, typed native presentation,
    /// control model, local shapes, and ready-to-assign CSS. Text is host text
    /// content, never trusted HTML.
    pub fn entries_json(&self) -> Result<String, JsValue> {
        self.snapshot.entries_json().map_err(js_error)
    }

    /// Returns the device-to-CSS matrix as `[a,b,c,d,e,f]` for host placement.
    pub fn device_to_css(&self) -> Vec<f64> {
        matrix(self.snapshot.device_to_css())
    }
}

/// The selection highlights of one page whose selection changed.
#[wasm_bindgen]
pub struct WebSelectionBatch {
    batch: SelectionBatch,
}

impl WebSelectionBatch {
    /// Wraps a renderer selection batch for export.
    pub fn from_batch(batch: SelectionBatch) -> Self {
        Self { batch }
    }
}

#[wasm_bindgen]
impl WebSelectionBatch {
    /// Returns the affected document page.
    pub fn page(&self) -> u32 {
        self.batch.page()
    }

    /// Returns the extraction revision to reject obsolete geometry.
    pub fn layout_revision(&self) -> u32 {
        self.batch.layout_revision()
    }

    /// Returns the selection revision to reject delayed pointer updates.
    pub fn selection_revision(&self) -> u32 {
        self.batch.selection_revision()
    }

    /// Returns the retained layout's logical device dimensions for viewport mapping.
    pub fn device_size(&self) -> Vec<f32> {
        let size = self.batch.device_size();
        vec![size.width, size.height]
    }

    /// Returns one stable highlight ID per rectangle, for host element reuse.
    pub fn keys(&self) -> Vec<u32> {
        self.batch.highlights().iter().map(|h| h.key).collect()
    }

    /// Returns packed `[left,top,right,bottom]` glyph bounds in the layout's device
    /// space. An empty batch clears the page's highlights.
    pub fn bounds(&self) -> Vec<f32> {
        self.batch
            .highlights()
            .iter()
            .flat_map(|h| [h.bounds.left, h.bounds.top, h.bounds.right, h.bounds.bottom])
            .collect()
    }
}

/// JS-facing document text selection; the Rust document layer installs page layouts.
#[wasm_bindgen]
pub struct WebSelectionController {
    selection: DocumentTextSelection,
}

impl WebSelectionController {
    /// Wraps a document text selection for export.
    pub fn from_selection(selection: DocumentTextSelection) -> Self {
        Self { selection }
    }

    /// Installs `page`'s text layout under `revision`.
    pub fn install_layout(
        &mut self,
        page: u32,
        revision: u32,
        size: Size,
        layout: Arc<PageTextLayout>,
    ) -> WebResult<()> {
        self.selection
            .install_layout(page, revision, size, layout)
            .map_err(WebError::from)
    }

    /// Makes selections run through the pages as `order` lists them.
    pub fn set_page_order(&mut self, order: &[u32]) -> WebResult<()> {
        self.selection.set_page_order(order).map_err(WebError::from)
    }

    /// Returns the revision of `page`'s installed layout, or `None` when it has none.
    pub fn installed_revision(&self, page: u32) -> WebResult<Option<u32>> {
        self.selection
            .installed_revision(page)
            .map_err(WebError::from)
    }

    /// Returns the lines of the selected text on each page.
    pub fn selected_lines(&self) -> WebResult<Vec<SelectedLines>> {
        self.selection.selected_lines().map_err(WebError::from)
    }
}

#[wasm_bindgen]
impl WebSelectionController {
    /// Returns `[page,layout_revision,glyph_index]`, or an empty array when there is no text.
    /// Coordinates must be mapped into the retained layout's device space by the host.
    pub fn hit_test(&self, page: u32, x: f32, y: f32) -> Result<Vec<u32>, JsValue> {
        self.selection
            .hit_test(page, pdf_graphics::point::Point::new(x, y))
            .map_err(WebError::from)
            .map(|hit| {
                hit.map(|hit| vec![hit.page, hit.layout_revision, hit.glyph_index])
                    .unwrap_or_default()
            })
            .map_err(js_error)
    }

    /// Sets anchor/focus triples or clears with empty input; validates lengths and revisions.
    pub fn select(&mut self, endpoints: Vec<u32>) -> Result<u32, JsValue> {
        let point = |page, layout_revision, glyph_index| SelectionPoint {
            page,
            layout_revision,
            glyph_index,
        };
        let span = match *endpoints.as_slice() {
            [] => None,
            [a, ar, ai, b, br, bi] => Some(SelectionSpan {
                anchor: point(a, ar, ai),
                focus: point(b, br, bi),
            }),
            _ => {
                return Err(js_error(crate::error::WebError::InvalidInput(
                    "selection endpoint length",
                )));
            }
        };
        self.selection
            .select(span)
            .map_err(WebError::from)
            .map_err(js_error)
    }

    /// Returns one batch per changed visible page; None requests a full visible snapshot.
    pub fn updates(
        &self,
        visible: Vec<u32>,
        since: Option<u32>,
    ) -> Result<Vec<WebSelectionBatch>, JsValue> {
        self.selection
            .updates(&visible, since)
            .map_err(WebError::from)
            .map(|batches| {
                batches
                    .into_iter()
                    .map(WebSelectionBatch::from_batch)
                    .collect()
            })
            .map_err(js_error)
    }

    /// Returns the selected text, with a newline between pages.
    pub fn selected_text(&self) -> Result<String, JsValue> {
        self.selection
            .selected_text()
            .map_err(WebError::from)
            .map_err(js_error)
    }

    /// Releases `page`'s layout; a selection covering it is invalidated.
    pub fn evict_page(&mut self, page: u32) -> Result<(), JsValue> {
        self.selection
            .evict_page(page)
            .map_err(WebError::from)
            .map_err(js_error)
    }
}

/// Checked browser command decoded before entering the document engine.
#[wasm_bindgen]
pub struct WebAnnotationEvent {
    event: AnnotationCommandRequest,
}
#[wasm_bindgen]
impl WebAnnotationEvent {
    /// Decodes a JSON command envelope.
    /// Returns a JavaScript error for invalid JSON or out-of-range identities and revisions.
    #[wasm_bindgen(constructor)]
    pub fn new(json: &str) -> Result<WebAnnotationEvent, JsValue> {
        Ok(Self {
            event: serde_json::from_str(json)
                .map_err(WebError::from)
                .map_err(js_error)?,
        })
    }
}

impl WebAnnotationEvent {
    /// Transfers the owned envelope for host-context validation and Core dispatch.
    pub fn into_event(self) -> AnnotationCommandRequest {
        self.event
    }
}

/// The font a text entry's value is edited in, registered by the host as a `FontFace`.
#[wasm_bindgen]
pub struct WebFieldFont {
    font: FieldFont,
}

impl WebFieldFont {
    /// Exports `font` to the browser.
    pub fn from_font(font: FieldFont) -> Self {
        Self { font }
    }
}

#[wasm_bindgen]
impl WebFieldFont {
    /// A family name unique to the program; entries sharing it share one face.
    #[wasm_bindgen(getter)]
    pub fn family(&self) -> String {
        self.font.family.clone()
    }

    /// The font program bytes.
    #[wasm_bindgen(getter)]
    pub fn data(&self) -> Vec<u8> {
        self.font.data.clone()
    }

    /// The distance between baselines, in ems, the value is painted with.
    #[wasm_bindgen(getter)]
    pub fn line_height(&self) -> f32 {
        self.font.line_height
    }
}

/// A document written to memory.
#[wasm_bindgen]
pub struct WebSavedDocument {
    saved: SavedDocument,
}

impl WebSavedDocument {
    /// Exports `saved` to the browser.
    pub fn from_saved(saved: SavedDocument) -> Self {
        Self { saved }
    }
}

#[wasm_bindgen]
impl WebSavedDocument {
    /// Takes the bytes of the file.
    pub fn take_file(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.saved.file)
    }

    /// Whether removed content can be recovered from the file, as it can when an encrypted
    /// document is updated.
    #[wasm_bindgen(getter)]
    pub fn keeps_removed_content(&self) -> bool {
        self.saved.keeps_removed_content
    }

    /// The names that renamed fields had before and that scripts in the file still use. The
    /// scripts stay as they are.
    #[wasm_bindgen(getter)]
    pub fn names_in_scripts(&self) -> Vec<String> {
        self.saved.names_in_scripts.iter().cloned().collect()
    }
}

/// A document written to memory without what was to be removed for good.
#[wasm_bindgen]
pub struct WebRedactedDocument {
    redacted: RedactedDocument,
}

impl WebRedactedDocument {
    /// Exports `redacted` to the browser.
    pub fn from_redacted(redacted: RedactedDocument) -> Self {
        Self { redacted }
    }
}

#[wasm_bindgen]
impl WebRedactedDocument {
    /// Takes the bytes of the file.
    pub fn take_file(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.redacted.file)
    }

    /// What was removed and checked, as JSON.
    pub fn report(&self) -> Result<String, JsValue> {
        serde_json::to_string(&self.redacted.report).map_err(|error| js_error(error.into()))
    }
}

/// Converts an affine transform into the six values consumed by browser APIs.
fn matrix(t: &pdf_graphics::transform::Transform) -> Vec<f64> {
    [t.sx, t.ky, t.kx, t.sy, t.tx, t.ty]
        .into_iter()
        .map(f64::from)
        .collect()
}

/// Preserves browser exceptions and stringifies other web backend errors.
fn js_error(error: crate::error::WebError) -> JsValue {
    match error {
        crate::error::WebError::Backend(pdf_graphics_web::WebCanvasBackendError::Browser(
            value,
        )) => value,
        other => JsValue::from_str(&other.to_string()),
    }
}
