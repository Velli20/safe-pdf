//! The document a browser host opens, renders, edits and saves.

use crate::{
    annotation_overlay::WebAnnotationOverlay,
    content_command::{ContentItem, WebContentCommand},
    content_target::WebContentTarget,
    copied_content::WebCopiedContent,
    document_navigation::DestinationMapper,
    document_signing::WebPreparedSignature,
    edit_session::{AddedPages, EditSession, EditedPage, EditedPages},
    form_command::{WebFormDataFormat, WebTabOrder},
    interop::{
        WebAnnotationEvent, WebAnnotationSnapshot, WebFieldFont, WebRedactedDocument,
        WebSavedDocument, WebSelectionBatch, WebSelectionController,
    },
    page_command::WebPageCommand,
    page_order::PageOrder,
    page_renderer::WebPageRenderer,
    page_scan::{WebPageScan, WebRecognizedText},
    paragraph::{WebParagraph, WebParagraphId, WebParagraphText},
    paragraph_change::WebParagraphCorrections,
    redaction::WebRedaction,
    text_markup_command::{PageTextArea, WebPageTextArea, WebTextMarkup},
    text_replacement::{ReplacedText, WebParagraphMatch, WebParagraphSpan, WebReplacementReport},
    text_search::{WebTextMatch, WebTextQuery},
    viewport::WebViewport,
    web_audit::WebSaveOptions,
    web_compare::{compare_document_texts, extract_document_text},
    web_compress::{WebCompressOptions, WebCompressedDocument},
    web_export::{WebExportOptions, WebMarkdownExport, plain_page_text, read_document_blocks},
};
use pdf_annotation_core::{ActionTrigger, models::AnnotationId, pdf_data::AnnotationDestination};
use pdf_document::{page::PdfPage, reader::PdfReader};
use pdf_form_data::FormData;
use pdf_graphics::{point::Point, size::Size, transform::Transform};
use pdf_graphics_web::{WebCanvas, WebCanvasBackend, WebCanvasOptions};
use pdf_page_content::{PageContent, PageObjectId};
use pdf_renderer::{DocumentTextSelection, PdfRenderer};
use pdf_writer::TabOrder;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use wasm_bindgen::prelude::*;

/// An open document with its mounted pages, annotations, text selection and changes.
///
/// Pages are given by their numbers: the zero-based indices they had when the document was
/// opened, and the numbers after those for pages added since. A page keeps its number when pages
/// are moved or removed, and `page_order` lists the numbers as the pages are ordered now. The
/// number of an added page can be given to another one once adding it was undone.
///
/// A document can be used on the main thread, or in a worker with an `OffscreenCanvas` for each
/// page. It stays in the thread that opened it, as do the objects it returns, such as annotation
/// snapshots. The JSON, numbers and bytes read from them can be sent to other threads. The font of
/// `field_font` has to be loaded as a `FontFace` by the thread that shows the control.
#[wasm_bindgen]
pub struct WebDocument {
    renderer: WebPageRenderer,
    overlay: WebAnnotationOverlay,
    selection: WebSelectionController,
    viewports: BTreeMap<u32, WebViewport>,
    content_revision: u32,
    viewport_revision: u32,
    edits: EditSession,
}

#[wasm_bindgen]
impl WebDocument {
    /// Parses user-provided bytes entirely within WebAssembly, decrypting them with
    /// `password` when given.
    #[wasm_bindgen(constructor)]
    pub fn new(bytes: Vec<u8>, password: Option<String>) -> Result<WebDocument, JsValue> {
        let document = PdfReader
            .read_from_bytes(bytes, password.as_deref().map(str::as_bytes))
            .map_err(error)?;
        let document = Arc::new(document);
        let count = u32::try_from(document.pages.len()).map_err(error)?;
        let overlay = WebAnnotationOverlay::new(&document).map_err(error)?;
        let fonts = pdf_text_engine::FontSystem::bundled();
        Ok(Self {
            edits: EditSession::new(Arc::clone(&document), Arc::clone(&fonts)).map_err(error)?,
            renderer: WebPageRenderer::new(PdfRenderer::new_with_font_system(document, fonts)),
            overlay,
            selection: WebSelectionController::from_selection(DocumentTextSelection::new(count)),
            viewports: BTreeMap::new(),
            content_revision: 1,
            viewport_revision: 0,
        })
    }

    /// Number of pages this document has now.
    pub fn page_count(&self) -> Result<u32, JsValue> {
        u32::try_from(self.edits.page_order().numbers().len()).map_err(error)
    }

    /// The numbers of the pages in their current order. Changes to pages, undoing and redoing
    /// can change it.
    pub fn page_order(&self) -> Vec<u32> {
        self.edits.page_order().numbers().to_vec()
    }

    /// Returns the displayed page dimensions in points, honoring CropBox and `/Rotate`.
    pub fn page_size(&self, page: u32) -> Result<Vec<f32>, JsValue> {
        self.page(page)?
            .page_size()
            .map(|size| vec![size.width, size.height])
            .ok_or_else(|| error(pdf_canvas::ViewportError::Bounds))
    }

    fn page(&self, page: u32) -> Result<&PdfPage, JsValue> {
        self.edits.page_order().position(page).map_err(error)?;
        self.renderer.page(page).map_err(error)
    }

    /// Renders page pixels and returns independently prepared annotation models.
    pub fn render(
        &mut self,
        page_index: u32,
        canvas: WebCanvas,
        zoom: f32,
        dpr: f32,
        rotation: u32,
    ) -> Result<WebAnnotationSnapshot, JsValue> {
        let revision = self.next_viewport_revision()?;
        let page = self.page(page_index)?;
        let viewport = WebViewport::for_page(page, zoom, dpr, rotation, revision).map_err(error)?;
        self.render_viewport(page_index, canvas, viewport)
    }

    /// Renders the page again through its mounted viewport, so canvas-painted widget
    /// appearances follow committed edits. Keeps the viewport revision, leaving drafts
    /// in other controls current.
    pub fn repaint(
        &mut self,
        page_index: u32,
        canvas: WebCanvas,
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
        canvas: WebCanvas,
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
            .map(WebFieldFont::from_font))
    }

    /// Marks the text entry `annotation` (a Core id) as being edited, or ends
    /// editing when `None`, and repaints `page_index`: the edited entry is painted
    /// without its value, which its control shows instead.
    pub fn edit(
        &mut self,
        page_index: u32,
        canvas: WebCanvas,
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
        canvas: WebCanvas,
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
        canvas: WebCanvas,
        width: u32,
        height: u32,
    ) -> Result<WebAnnotationSnapshot, JsValue> {
        let revision = self.next_viewport_revision()?;
        let page = self.page(page_index)?;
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
            .pointer_to_device(Point::new(x, y))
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

    /// Places points on a mounted page in device coordinates. `points` holds the horizontal and
    /// vertical coordinate of each one in page space, and so does the result.
    pub fn page_to_device(&self, page: u32, points: Vec<f32>) -> Result<Vec<f32>, JsValue> {
        let (pairs, []) = points.as_chunks::<2>() else {
            return Err(error("points need two coordinates each"));
        };
        let viewport = self.viewport(page)?.page();
        let mut placed = Vec::with_capacity(points.len());
        for [x, y] in pairs {
            let point = viewport.map_page_point(Point::new(*x, *y)).map_err(error)?;
            placed.extend([point.x, point.y]);
        }
        Ok(placed)
    }

    /// Searches the text of a page, as edited so far, for a JSON `WebTextQuery`. Returns a JSON
    /// array of `WebTextMatch` values in the order the page draws them. The page does not have to
    /// be mounted. To search the document, call it for each number in `page_order`, which lets the
    /// host show progress or stop in between.
    ///
    /// Text that continues on another line is not found, but `find_in_paragraphs` finds it. That of
    /// annotations and fields is not found either.
    /// The positions are valid until the page changes.
    pub fn find_text(&self, page: u32, query: &str) -> Result<String, JsValue> {
        let query = WebTextQuery::from_json(query).map_err(error)?;
        self.page(page)?;
        let found = self
            .renderer
            .find_text(page, &query.into())
            .map_err(error)?;
        let found: Vec<WebTextMatch> = found.into_iter().map(WebTextMatch::from).collect();
        serde_json::to_string(&found).map_err(error)
    }

    /// Returns what a page says, as edited so far, as a JSON `WebPageReading`: its text, images and
    /// annotations in the order they are read, with their roles and places, for readers that
    /// cannot see the page. The page does not have to be mounted.
    ///
    /// The tags of the document tell roles and order where there are some, and what they mark as an
    /// artifact is left out. Otherwise paragraphs and lists are guessed.
    pub fn page_reading(&self, page: u32) -> Result<String, JsValue> {
        let reading = self.edits.page_reading(page).map_err(error)?;
        serde_json::to_string(&reading).map_err(error)
    }

    /// Searches the paragraphs of a page, as edited so far, for a JSON `WebTextQuery`, also for text
    /// that continues on the next line. Returns a JSON array of `WebParagraphMatch` values, which
    /// `replace_text` takes. The page does not have to be mounted.
    ///
    /// Text in forms is not found, unless `target` leads to the form, as in `content_items`. The
    /// matches are valid until the page changes.
    pub fn find_in_paragraphs(
        &self,
        page: u32,
        query: &str,
        target: Option<String>,
    ) -> Result<String, JsValue> {
        let query = WebTextQuery::from_json(query).map_err(error)?;
        let target = WebContentTarget::from_json(target.as_deref()).map_err(error)?;
        self.page(page)?;
        let content = self.content(page, &target)?;
        let found = content.find_in_paragraphs(&query.into()).into_iter();
        let found: Vec<_> = found.map(WebParagraphMatch::from).collect();
        serde_json::to_string(&found).map_err(error)
    }

    /// Replaces the text of `matches`, a JSON array of those that `find_in_paragraphs` returned for
    /// the page and `target`, or of `WebParagraphSpan` values, by `text`. The lines of their
    /// paragraphs are broken again. Lines that are added are drawn over what is below. The page does
    /// not have to be mounted.
    ///
    /// Returns a `WebReplacementReport` as JSON, with the pages that the host renders again. Matches
    /// that cannot be replaced stay as they are and are in it with the reason. When this fails, it
    /// has no effect.
    ///
    /// To replace matches on several pages in one step to undo, call it for each page between
    /// `begin_change_group` and `end_change_group`.
    pub fn replace_text(
        &mut self,
        page: u32,
        matches: &str,
        text: String,
        target: Option<String>,
    ) -> Result<String, JsValue> {
        let spans: Vec<WebParagraphSpan> = serde_json::from_str(matches).map_err(error)?;
        let target = WebContentTarget::from_json(target.as_deref()).map_err(error)?;
        let spans = spans.into_iter().map(Into::into).collect();
        let replaced = self.edits.replace_text(page, &target, spans, text);
        let ReplacedText { edited, report } = replaced.map_err(error)?;
        let pages = self.show_all(edited)?;
        serde_json::to_string(&WebReplacementReport::new(report, pages)).map_err(error)
    }

    /// The fonts that `replace_text` would show `text` in, without changing anything. Returns a JSON
    /// array of `NewTextFont` values. Matches that cannot be replaced are left out.
    pub fn preview_replacement_fonts(
        &self,
        page: u32,
        matches: &str,
        text: String,
        target: Option<String>,
    ) -> Result<String, JsValue> {
        let spans: Vec<WebParagraphSpan> = serde_json::from_str(matches).map_err(error)?;
        let target = WebContentTarget::from_json(target.as_deref()).map_err(error)?;
        let spans = spans.into_iter().map(Into::into).collect();
        let fonts = self
            .edits
            .preview_replacement_fonts(page, &target, spans, text);
        serde_json::to_string(&fonts.map_err(error)?).map_err(error)
    }

    /// Adds the font at `face_index`, or else the first, of the TrueType or OpenType file or
    /// collection `file`, for characters that the fonts of the document and the bundled ones
    /// lack, and for fonts that the document does not embed. Of all fonts added, the one closest
    /// to the font of the text is used, in whatever order they are added. New text uses it too, if
    /// it may be embedded. `substituted_fonts` tells which fonts a page uses.
    ///
    /// Mounted pages show it after `repaint`. WOFF files have to be unpacked first.
    pub fn add_fallback_font(&self, file: Vec<u8>, face_index: Option<u32>) -> Result<(), JsValue> {
        self.renderer
            .font_system()
            .add_fallback_font(file, face_index.unwrap_or_default())
            .map_err(error)
    }

    /// The characters of a page, with its annotations and fields, that no available font can
    /// draw. Returns a JSON object with the characters of each script by its ISO 15924 code, such
    /// as `Hebr` or `Hani`, which is empty when nothing is missing. Those that several scripts
    /// share are listed under `Zyyy`. The page does not have to be mounted.
    pub fn missing_characters(&self, page: u32) -> Result<String, JsValue> {
        self.page(page)?;
        let missing = self.renderer.missing_characters(page, &self.overlay);
        serde_json::to_string(&missing.map_err(error)?.by_script()).map_err(error)
    }

    /// The fonts that are drawn on a page, with its annotations and fields, instead of those the
    /// document asks for, because it does not embed them or they lack characters. Returns a JSON
    /// array of `FontSubstitution` values. The page does not have to be mounted.
    pub fn substituted_fonts(&self, page: u32) -> Result<String, JsValue> {
        self.page(page)?;
        let fonts = self.renderer.substituted_fonts(page, &self.overlay);
        serde_json::to_string(&fonts.map_err(error)?).map_err(error)
    }

    /// The characters of `text`, which is not in the document yet, that no available font can
    /// draw, as `missing_characters` returns them. Fonts added with `add_font` do not count, nor
    /// do fallback fonts whose license forbids to embed them.
    pub fn missing_characters_in(&self, text: &str) -> Result<String, JsValue> {
        let missing = self.edits.missing_characters_in(text);
        serde_json::to_string(&missing.map_err(error)?.by_script()).map_err(error)
    }

    /// Returns the bookmarks as a JSON array of `WebBookmark` values, each followed by those
    /// below it. Those that lead to removed pages have no destination. What is damaged is left
    /// out. Changes to pages, undoing and redoing can change them.
    pub fn outline(&self) -> Result<String, JsValue> {
        let outline = self.edits.outline().map_err(error)?;
        let bookmarks = self.destinations().outline(outline).map_err(error)?;
        serde_json::to_string(&bookmarks).map_err(error)
    }

    /// Finds the place that the destination of a link or `GoTo` action, in JSON as annotations
    /// and actions state it, stands for. Returns a `WebDestination` as JSON, or `undefined` when
    /// the document has no such place or not any more.
    pub fn resolve_destination(&self, destination: &str) -> Result<Option<String>, JsValue> {
        let destination: AnnotationDestination =
            serde_json::from_str(destination).map_err(error)?;
        let resolved = self
            .edits
            .resolve_destination(&destination)
            .map_err(error)?;
        let Some(resolved) = resolved else {
            return Ok(None);
        };
        let place = self.destinations().destination(resolved).map_err(error)?;
        serde_json::to_string(&place).map(Some).map_err(error)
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

    /// Returns where the selected text is, as a JSON array with a `WebPageTextArea` for each page
    /// it is on. A line has one area, or several when wide gaps divide it. An empty selection
    /// has none.
    ///
    /// Fails when the text changed since it was selected or one of the pages is not mounted.
    pub fn selection_quads(&self) -> Result<String, JsValue> {
        let areas = self.selected_areas()?.into_iter();
        let areas: Vec<_> = areas.map(WebPageTextArea::from).collect();
        serde_json::to_string(&areas).map_err(error)
    }

    /// Marks the selected text as the JSON `WebTextMarkup` says, with one annotation on each page
    /// it is on. All of them are one step to undo. Returns a JSON array of `CreatedMarkup`
    /// values, which is empty when nothing is selected. The host requests the annotations of the
    /// pages in it again. A failed change has no effect.
    ///
    /// Fails when `selection_quads` does. Annotation commands sent afterwards have to expect the
    /// new `annotation_revision`.
    pub fn mark_selection(&mut self, markup: &str) -> Result<String, JsValue> {
        let markup = WebTextMarkup::from_json(markup).map_err(error)?;
        let areas = self.selected_areas()?;
        let created = self
            .edits
            .mark_text(&mut self.overlay, &markup, areas)
            .map_err(error)?;
        serde_json::to_string(&created).map_err(error)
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
            .and_then(|p| self.renderer.page(p).ok())
            .and_then(|p| p.page_bounds(None))
            .map(|displayed| *displayed.bounds());
        let receipt = self
            .edits
            .edit_annotation(&mut self.overlay, event, viewport, bounds)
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
    /// pages the host must request again and the actions it performs itself. Hiding or showing
    /// annotations can be undone.
    pub fn perform_action(&mut self, annotation: u32, trigger: &str) -> Result<String, JsValue> {
        let id = AnnotationId(annotation);
        let trigger: ActionTrigger = serde_json::from_str(trigger).map_err(error)?;
        let receipt = self
            .edits
            .perform_action(&mut self.overlay, id, trigger)
            .map_err(error)?;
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
    ///
    /// `target` is a JSON `WebContentTarget`. With the identity of a form on the page, the items
    /// are those that the form draws. This fails when it does not lead to a form, as can happen
    /// after a change.
    pub fn content_items(
        &self,
        page_index: u32,
        target: Option<String>,
    ) -> Result<String, JsValue> {
        let target = WebContentTarget::from_json(target.as_deref()).map_err(error)?;
        let page_to_device = self.viewport(page_index)?.page().page_to_device();
        let content = self.content(page_index, &target)?;
        let items = ContentItem::list(&content, page_to_device);
        serde_json::to_string(&items).map_err(error)
    }

    /// Returns the paragraphs found on a mounted page as a JSON array of `WebParagraph` values,
    /// placed in device coordinates. They are valid until the page changes. `target` is as in
    /// `content_items`.
    ///
    /// Where paragraphs are found wrongly, `corrections` joins and divides them: a JSON array of
    /// `WebParagraphCorrection` values, which are made in order. `paragraph_text` and the
    /// `change_paragraph` command then need the same ones.
    pub fn paragraphs(
        &self,
        page_index: u32,
        target: Option<String>,
        corrections: Option<String>,
    ) -> Result<String, JsValue> {
        let corrections = WebParagraphCorrections::from_json(corrections.as_deref());
        let corrections = corrections.map_err(error)?;
        let target = WebContentTarget::from_json(target.as_deref()).map_err(error)?;
        let page_to_device = self.viewport(page_index)?.page().page_to_device();
        let content = self.content(page_index, &target)?;
        let paragraphs = WebParagraph::list(&content, &corrections, page_to_device);
        serde_json::to_string(&paragraphs.map_err(error)?).map_err(error)
    }

    /// Reads one of the `paragraphs` of a mounted page, given by its `column` and `index`, for
    /// placing carets and selections in it. `target` and `corrections` are as in `paragraphs`. The
    /// `replace_in_paragraph` command changes its text, and `change_paragraph` also its look.
    pub fn paragraph_text(
        &self,
        page_index: u32,
        column: usize,
        index: usize,
        target: Option<String>,
        corrections: Option<String>,
    ) -> Result<WebParagraphText, JsValue> {
        let corrections = WebParagraphCorrections::from_json(corrections.as_deref());
        let corrections = corrections.map_err(error)?;
        let target = WebContentTarget::from_json(target.as_deref()).map_err(error)?;
        let page_to_device = self.viewport(page_index)?.page().page_to_device();
        let content = self.content(page_index, &target)?;
        let id = WebParagraphId { column, index };
        WebParagraphText::read(&content, &corrections, id, page_to_device).map_err(error)
    }

    /// Changes the content of a mounted page, or adds to it, as the JSON `WebContentCommand` says.
    /// Returns the pages that the host renders again. A failed change has no effect.
    ///
    /// `target` is a JSON `WebContentTarget`, for changing what a form on the page draws instead,
    /// in this place or wherever it is used. Only what is within the bounds of the form is shown.
    /// Annotations that draw the same form look as before until the document is opened again.
    ///
    /// What is added is not tagged, also in documents with a logical structure.
    pub fn change_content(
        &mut self,
        page_index: u32,
        command: &str,
        target: Option<String>,
    ) -> Result<Vec<u32>, JsValue> {
        let target = WebContentTarget::from_json(target.as_deref()).map_err(error)?;
        let command = WebContentCommand::from_json(command).map_err(error)?;
        let page_to_device = *self.viewport(page_index)?.page().page_to_device();
        let edited = self
            .edits
            .apply(page_index, &target, command, &page_to_device)
            .map_err(error)?;
        self.show_all(edited)
    }

    /// The fonts that `change_content` would show the new text of `command` in, without changing
    /// anything. Returns a JSON array of `NewTextFont` values, which is empty for commands
    /// without new text. Fails when the change is not possible.
    pub fn preview_content_fonts(
        &self,
        page_index: u32,
        command: &str,
        target: Option<String>,
    ) -> Result<String, JsValue> {
        let target = WebContentTarget::from_json(target.as_deref()).map_err(error)?;
        let command = WebContentCommand::from_json(command).map_err(error)?;
        let page_to_device = self.viewport(page_index)?.page().page_to_device();
        let fonts = self
            .edits
            .preview_fonts(page_index, &target, command, page_to_device);
        serde_json::to_string(&fonts.map_err(error)?).map_err(error)
    }

    /// Copies objects of a mounted page, given by their identities, for `paste_content` of this or
    /// another document. `target` is as in `change_content`. The document does not change.
    ///
    /// Later changes to the document do not affect the copy. The host frees it.
    pub fn copy_content(
        &self,
        page_index: u32,
        objects: Vec<usize>,
        target: Option<String>,
    ) -> Result<WebCopiedContent, JsValue> {
        let target = WebContentTarget::from_json(target.as_deref()).map_err(error)?;
        let page_to_device = self.viewport(page_index)?.page().page_to_device();
        let objects: Vec<_> = objects.into_iter().map(PageObjectId).collect();
        self.edits
            .copy_content(page_index, &target, &objects, page_to_device)
            .map_err(error)
    }

    /// Draws copied content above everything on a mounted page. It is displayed upright, `right`
    /// and `down` device units away from where it was on its own page. `target` and the result are
    /// as in `change_content`. A failed change has no effect.
    ///
    /// The content keeps its look and layers. It is not tagged.
    pub fn paste_content(
        &mut self,
        page_index: u32,
        copied: &WebCopiedContent,
        right: f32,
        down: f32,
        target: Option<String>,
    ) -> Result<Vec<u32>, JsValue> {
        let target = WebContentTarget::from_json(target.as_deref()).map_err(error)?;
        let page_to_device = *self.viewport(page_index)?.page().page_to_device();
        let edited = self
            .edits
            .paste_content(
                &mut self.overlay,
                page_index,
                &target,
                copied,
                Point::new(right, down),
                &page_to_device,
            )
            .map_err(error)?;
        self.show_all(edited)
    }

    /// Adds a TrueType or OpenType font file for new text, and returns the number that the
    /// `added` font of an `add_text` command takes. It stays in memory until the document is
    /// freed, and is only written to it when text uses it.
    pub fn add_font(&mut self, file: Vec<u8>) -> Result<usize, JsValue> {
        self.edits.add_font(file).map_err(error)
    }

    /// Adds a JPEG, JPEG 2000 or PNG file above the content of a mounted page. The image keeps its
    /// proportions in the middle of the rectangle with the left, top, right and bottom edges
    /// `bounds` in device coordinates. `target` and the result are as in `change_content`. A
    /// failed change has no effect.
    pub fn add_image(
        &mut self,
        page_index: u32,
        file: Vec<u8>,
        bounds: Vec<f32>,
        target: Option<String>,
    ) -> Result<Vec<u32>, JsValue> {
        let target = WebContentTarget::from_json(target.as_deref()).map_err(error)?;
        let bounds = <[f32; 4]>::try_from(bounds).map_err(|_| error("bounds need four edges"))?;
        let page_to_device = *self.viewport(page_index)?.page().page_to_device();
        let edited = self
            .edits
            .add_image(page_index, &target, file, bounds, &page_to_device)
            .map_err(error)?;
        self.show_all(edited)
    }

    /// Draws a JPEG, JPEG 2000 or PNG file in the place of an image, given by its object identity.
    /// `target` and the result are as in `change_content`.
    pub fn replace_image(
        &mut self,
        page_index: u32,
        object: usize,
        file: Vec<u8>,
        target: Option<String>,
    ) -> Result<Vec<u32>, JsValue> {
        let target = WebContentTarget::from_json(target.as_deref()).map_err(error)?;
        let edited = self
            .edits
            .replace_image(page_index, &target, object, file)
            .map_err(error)?;
        self.show_all(edited)
    }

    /// Moves, turns, crops or removes pages as the JSON `WebPageCommand` says. Returns the pages
    /// that the host has to render with `render` again; `page_order` tells which are left and
    /// where they are. A failed change has no effect.
    pub fn change_pages(&mut self, command: &str) -> Result<Vec<u32>, JsValue> {
        let command = WebPageCommand::from_json(command).map_err(error)?;
        let page_to_device = match command.placed_page() {
            Some(page) => Some(*self.viewport(page)?.page().page_to_device()),
            None => None,
        };
        let edited = self
            .edits
            .change_pages(&mut self.overlay, &command, page_to_device.as_ref())
            .map_err(error)?;
        self.show_all(edited)
    }

    /// Finds out whether a page, as edited so far, consists of a scan, and whether it has text.
    /// Returns a `WebPageScan` as JSON. The page does not have to be mounted.
    pub fn page_scan(&self, page: u32) -> Result<String, JsValue> {
        let size = self.page(page)?.page_size();
        let size = size.ok_or_else(|| error(pdf_canvas::ViewportError::Bounds))?;
        let scan = self.renderer.page_scan(page).map_err(error)?;
        serde_json::to_string(&WebPageScan::new(&scan, size)).map_err(error)
    }

    /// Draws a page as it is displayed, without annotations, for recognizing its text. `scale` is
    /// the number of pixels per point, or the `recognition_scale` of `page_scan` when it is left
    /// out. The page does not have to be mounted, and stays mounted as it is.
    pub fn render_for_recognition(
        &self,
        page: u32,
        canvas: WebCanvas,
        scale: Option<f32>,
    ) -> Result<(), JsValue> {
        let displayed = self.page(page)?;
        let size = displayed.page_size();
        let size = size.ok_or_else(|| error(pdf_canvas::ViewportError::Bounds))?;
        let scale = match scale {
            Some(scale) => scale,
            None => {
                let scan = self.renderer.page_scan(page).map_err(error)?;
                scan.recognition_scale(size)
            }
        };
        let viewport = WebViewport::for_page(displayed, scale, 1.0, 0, 0).map_err(error)?;
        let options = WebCanvasOptions::default();
        let mut backend =
            WebCanvasBackend::new(canvas, *viewport.canvas(), options).map_err(error)?;
        self.renderer
            .render_content(page, &mut backend, &viewport, &self.overlay)
            .map_err(error)
    }

    /// Adds text that the host recognized on an image of a page, such as one that
    /// `render_for_recognition` drew, as the JSON `WebRecognizedText` says. It is invisible, but
    /// can be found, selected and copied. The page does not have to be mounted. Returns the pages
    /// that the host renders again. A failed change has no effect.
    ///
    /// Text that was added before stays. The text is not tagged.
    pub fn add_recognized_text(&mut self, page: u32, text: &str) -> Result<Vec<u32>, JsValue> {
        let text = WebRecognizedText::from_json(text).map_err(error)?;
        let edited = self.edits.add_recognized_text(page, text.into());
        self.show_all(edited.map_err(error)?)
    }

    /// Turns what a page draws back by `skew`, the clockwise angle in degrees by which its lines are
    /// turned as displayed, such as `measure_skew` returns. Annotations stay where they are.
    /// Returns the pages that the host renders again. A failed change has no effect.
    pub fn straighten_page(&mut self, page: u32, skew: f32) -> Result<Vec<u32>, JsValue> {
        let edited = self.edits.straighten_page(page, skew).map_err(error)?;
        self.show_all(edited)
    }

    /// Inserts a copy of a page after it, with its annotations and field values as they are now.
    /// The fields of the copy are independent of the originals. Returns the `CopiedPages` as
    /// JSON; the host renders the pages in it with `render`. A failed change has no effect.
    ///
    /// Annotation commands sent afterwards have to expect the new `annotation_revision`.
    pub fn duplicate_page(&mut self, page: u32) -> Result<String, JsValue> {
        let added = self
            .edits
            .duplicate_page(&mut self.overlay, page)
            .map_err(error)?;
        self.show_added(added)
    }

    /// Inserts pages of another PDF file before the page at the current index `to`, or at the
    /// end when `to` is the page count. `password` opens an encrypted file. `pages` are the
    /// zero-based indices of the pages in that file, in the order to insert them; all when left
    /// out. Returns the `CopiedPages` as `duplicate_page` does. A failed change has no effect.
    ///
    /// Tags, page labels and attachments are not copied. The file stays in memory as long as the
    /// step can be undone or made again. Saving fails when a field created here before has the
    /// name that a copied field got.
    pub fn import_pages(
        &mut self,
        file: Vec<u8>,
        password: Option<String>,
        to: usize,
        pages: Option<Vec<usize>>,
    ) -> Result<String, JsValue> {
        let source = PdfReader
            .read_from_bytes(file, password.as_deref().map(str::as_bytes))
            .map_err(error)?;
        let added = self
            .edits
            .import_pages(&mut self.overlay, to, Arc::new(source), pages)
            .map_err(error)?;
        self.show_added(added)
    }

    /// Writes the values of the form fields as they are now to a file in `format`, a JSON
    /// `WebFormDataFormat`. Passwords are left out.
    pub fn export_form_data(&self, format: &str) -> Result<Vec<u8>, JsValue> {
        let format: WebFormDataFormat = serde_json::from_str(format).map_err(error)?;
        let data = FormData::of_fields(&self.overlay.snapshot().data().fields);
        data.write(format.into()).map_err(error)
    }

    /// Fills in the values of the FDF or XFDF file `file`, as one step to undo. Returns a
    /// `WebFormFillReport` as JSON, with the pages whose annotations the host requests again.
    /// Annotation commands sent afterwards have to expect the revision in it.
    pub fn import_form_data(&mut self, file: &[u8]) -> Result<String, JsValue> {
        let data = FormData::read(file).map_err(error)?;
        let report = self
            .edits
            .fill_form(&mut self.overlay, &data)
            .map_err(error)?;
        serde_json::to_string(&report).map_err(error)
    }

    /// The order in which the tab key goes through a page, as a JSON `WebTabOrder` or `null`.
    pub fn tab_order(&self, page: u32) -> Result<String, JsValue> {
        let order = self.edits.tab_order(page).map_err(error)?;
        serde_json::to_string(&order.map(WebTabOrder::from)).map_err(error)
    }

    /// Sets the order in which the tab key goes through a page to a JSON `WebTabOrder`, or leaves
    /// it to the viewer for `null`.
    pub fn set_tab_order(&mut self, page: u32, order: &str) -> Result<(), JsValue> {
        let order: Option<WebTabOrder> = serde_json::from_str(order).map_err(error)?;
        self.edits
            .set_tab_order(page, order.map(TabOrder::from))
            .map_err(error)
    }

    /// The Core ids of the annotations of a page, widgets included, in the order in which the
    /// saved page lists them.
    pub fn annotation_order(&self, page: u32) -> Result<Vec<u32>, JsValue> {
        let order = self.edits.annotation_order(&self.overlay, page);
        let order = order.map_err(error)?.into_iter();
        Ok(order.map(|id| id.0).collect())
    }

    /// Makes the saved page list the annotations with the Core ids `order` in that order, which
    /// the tab key can follow. The others keep their places.
    pub fn set_annotation_order(&mut self, page: u32, order: Vec<u32>) -> Result<(), JsValue> {
        let order = order.into_iter().map(AnnotationId).collect();
        self.edits.set_annotation_order(page, order).map_err(error)
    }

    /// Makes the changes from now on one step to undo, until `end_change_group`, `undo` or
    /// `redo`. A change that fails is not part of it.
    pub fn begin_change_group(&mut self) {
        self.edits.begin_group();
    }

    /// Makes each change from now on a step of its own again.
    pub fn end_change_group(&mut self) {
        self.edits.end_group();
    }

    /// Whether a change to pages, their content, annotations or fields can be undone.
    pub fn can_undo(&self) -> bool {
        self.edits.can_undo()
    }

    /// Whether an undone change can be made again.
    pub fn can_redo(&self) -> bool {
        self.edits.can_redo()
    }

    /// Undoes the last change to pages, their content, annotations or fields, or the last group
    /// of them. Returns the pages that changed or are back, which the host renders again; none
    /// when there is nothing to undo. Those that were turned or cropped, or are back, have to be
    /// rendered with `render`. `page_order` can be another one afterwards.
    pub fn undo(&mut self) -> Result<Vec<u32>, JsValue> {
        let edited = self.edits.undo(&mut self.overlay).map_err(error)?;
        self.show_all(edited.unwrap_or_default())
    }

    /// Makes the change or group again that was undone last, and returns the pages that changed
    /// as `undo` does.
    pub fn redo(&mut self) -> Result<Vec<u32>, JsValue> {
        let edited = self.edits.redo(&mut self.overlay).map_err(error)?;
        self.show_all(edited.unwrap_or_default())
    }

    /// Writes the document with all changes, including those to annotations and fields.
    pub fn save(&self) -> Result<WebSavedDocument, JsValue> {
        self.edits
            .save(&self.overlay)
            .map(WebSavedDocument::from_saved)
            .map_err(error)
    }

    /// Writes the document with all changes as a new file, without what `redaction` asks to remove
    /// for good, a `WebRedaction` in JSON. The new file is searched before it is returned. This
    /// fails with every reason when something cannot be removed or checked, or needs a decision.
    /// The open document stays as it is.
    pub fn save_redacted(&self, redaction: &str) -> Result<WebRedactedDocument, JsValue> {
        let redaction = WebRedaction::from_json(redaction).map_err(error)?;
        self.edits
            .save_redacted(&redaction, &self.overlay)
            .map(WebRedactedDocument::from_redacted)
            .map_err(error)
    }

    /// Writes the document as it was opened, followed by all changes. Unlike [`Self::save`], this
    /// keeps signatures that the changes do not break.
    pub fn save_incremental(&self) -> Result<WebSavedDocument, JsValue> {
        self.edits
            .save_incremental(&self.overlay)
            .map(WebSavedDocument::from_saved)
            .map_err(error)
    }

    /// Validates the signatures of the document as it was opened, and returns a JSON
    /// `WebSignatureValidation`. Signatures that later changes removed are listed separately, as
    /// long as they are still in the file.
    ///
    /// Only the certificates `trusted`, in PEM or DER format, and those issued by them are
    /// trusted. `now` is the current time as `Date.now()` returns it.
    pub fn signatures(&self, trusted: Option<Vec<u8>>, now: f64) -> Result<String, JsValue> {
        self.edits
            .signatures(trusted.as_deref(), now)
            .map_err(error)
    }

    /// What the changes made since the document was opened mean for each of its signatures when
    /// they are saved with [`Self::save_incremental`] or signed, as a JSON array of
    /// `WebSignatureImpact` values. [`Self::save`] breaks all signatures of a document that is
    /// not encrypted.
    pub fn signature_impacts(&self) -> Result<String, JsValue> {
        self.edits.signature_impacts(&self.overlay).map_err(error)
    }

    /// Prepares signing the document with all changes. `request` is a JSON
    /// `WebSignatureRequest`, and `certificates` are those of the signer, first, and of the
    /// issuers, in PEM or DER format. The host signs the bytes and passes only the signature
    /// back.
    pub fn prepare_signature(
        &self,
        request: &str,
        certificates: Vec<u8>,
    ) -> Result<WebPreparedSignature, JsValue> {
        self.edits
            .prepare_signature(&self.overlay, request, &certificates)
            .map_err(error)
    }

    /// Evicts a page's browser assets and extracted layout.
    pub fn evict_page(&mut self, page: u32) -> Result<(), JsValue> {
        self.overlay.remove_page(page);
        self.selection.evict_page(page)?;
        self.viewports.remove(&page);
        Ok(())
    }

    /// Saves a compressed/optimized copy of the document with its current edits.
    ///
    /// `options_json` accepts `{ "preset"?: "high"|"balanced"|"smallest", "max_dpi"?: number,
    /// "jpeg_quality"?: number, "remove_unused"?: boolean, "recompress_streams"?: boolean }`.
    pub fn save_compressed(&self, options_json: &str) -> Result<WebCompressedDocument, JsError> {
        let options = WebCompressOptions::from_json(options_json).map_err(js_err)?;
        self.edits
            .save_compressed(&self.overlay, &options)
            .map_err(js_err)
    }

    /// Exports the document (or selected 0-based page indices) to GitHub Flavored Markdown.
    ///
    /// `options_json` accepts `{ "pages"?: number[], "image_folder"?: string }`.
    pub fn export_markdown(
        &self,
        options_json: Option<String>,
    ) -> Result<WebMarkdownExport, JsError> {
        let options = WebExportOptions::from_json(options_json.as_deref()).map_err(js_err)?;
        let blocks = read_document_blocks(
            &self.renderer,
            self.edits.page_order(),
            self.edits.raw_metadata(),
            &options,
        )
        .map_err(js_err)?;
        let folder = options.image_folder.as_deref().unwrap_or("");
        Ok(WebMarkdownExport::from_blocks(&blocks, folder))
    }

    /// Exports the document (or selected 0-based page indices) to a Word (`.docx`) byte buffer.
    ///
    /// `options_json` accepts `{ "pages"?: number[] }`.
    pub fn export_word(&self, options_json: Option<String>) -> Result<Vec<u8>, JsError> {
        let options = WebExportOptions::from_json(options_json.as_deref()).map_err(js_err)?;
        let blocks = read_document_blocks(
            &self.renderer,
            self.edits.page_order(),
            self.edits.raw_metadata(),
            &options,
        )
        .map_err(js_err)?;
        blocks.to_word().map_err(js_err)
    }

    /// Extracts plain Unicode text for the 0-based page index `page` in current document order.
    pub fn page_text(&self, page: usize) -> Result<String, JsError> {
        let page_number = *self
            .edits
            .page_order()
            .numbers()
            .get(page)
            .ok_or_else(|| JsError::new("page index out of range"))?;
        let text = self.renderer.page_text(page_number).map_err(js_err)?;
        Ok(plain_page_text(&text))
    }

    /// Compares this document's text against `other` and returns a structured JSON diff report.
    pub fn compare_text(&self, other: &WebDocument) -> Result<String, JsError> {
        let before =
            extract_document_text(&self.renderer, self.edits.page_order()).map_err(js_err)?;
        let after =
            extract_document_text(&other.renderer, other.edits.page_order()).map_err(js_err)?;
        let report = compare_document_texts(before, after);
        serde_json::to_string(&report).map_err(js_err)
    }

    /// Adds a text watermark across the selected pages (or all pages when omitted).
    ///
    /// `options_json` accepts `{ text, pages?, font_size?, opacity?, rotation?, color?: [r,g,b],
    /// layer?: "over"|"under", name? }`.
    pub fn add_watermark(&mut self, options_json: &str) -> Result<(), JsError> {
        let edited = self.edits.add_watermark(options_json).map_err(js_err)?;
        self.show_all(edited).map_err(js_value_to_err)?;
        Ok(())
    }

    /// Adds running headers and/or footers across the selected pages (supporting `{page}` and `{pages}`).
    ///
    /// `options_json` accepts `{ pages?, header_left?, header_center?, header_right?, footer_left?,
    /// footer_center?, footer_right?, font_size?, margin?, color?: [r,g,b], name? }`.
    pub fn add_header_footer(&mut self, options_json: &str) -> Result<(), JsError> {
        let edited = self.edits.add_header_footer(options_json).map_err(js_err)?;
        self.show_all(edited).map_err(js_value_to_err)?;
        Ok(())
    }

    /// Lists marked stamps (headers, footers, watermarks) on the 0-based page index `page` as JSON.
    pub fn stamps(&self, page: usize) -> Result<String, JsError> {
        let list = self.edits.stamps(page).map_err(js_err)?;
        serde_json::to_string(&list).map_err(js_err)
    }

    /// Removes matching stamps from the selected pages (or all pages) and returns the count removed.
    ///
    /// `options_json` accepts `{ pages?, name? }`.
    pub fn remove_stamps(&mut self, options_json: &str) -> Result<usize, JsError> {
        let (edited, removed) = self.edits.remove_stamps(options_json).map_err(js_err)?;
        self.show_all(edited).map_err(js_value_to_err)?;
        Ok(removed)
    }

    /// Checks accessibility against `"pdf-ua-1"` or `"pdf-ua-2"` (default `"pdf-ua-2"`) and
    /// returns a JSON report with `{ conformance, passed, error_count, warning_count, findings }`.
    pub fn check_accessibility(&self, conformance: Option<String>) -> Result<String, JsError> {
        let report = self
            .edits
            .check_accessibility(&self.overlay, conformance.as_deref())
            .map_err(js_err)?;
        serde_json::to_string(&report).map_err(js_err)
    }

    /// Returns document metadata as JSON `{ title?, author?, subject?, keywords?, creator?, producer?, language? }`.
    pub fn metadata(&self) -> Result<String, JsError> {
        let meta = self.edits.web_metadata().map_err(js_err)?;
        serde_json::to_string(&meta).map_err(js_err)
    }

    /// Updates document metadata fields from a JSON object as an undoable edit.
    pub fn set_metadata(&mut self, json: &str) -> Result<(), JsError> {
        self.edits.set_metadata(json).map_err(js_err)
    }

    /// Saves the document with custom password encryption, permissions, and compression options.
    ///
    /// `options_json` accepts `{ user_password?, owner_password?, permissions?: { print?, copy?,
    /// modify?, annotate? }, compression?: "default"|"smallest"|"none" }`.
    pub fn save_with_options(&self, options_json: &str) -> Result<WebSavedDocument, JsError> {
        let options = WebSaveOptions::from_json(options_json).map_err(js_err)?;
        self.edits
            .save_with_options(&self.overlay, &options)
            .map(WebSavedDocument::from_saved)
            .map_err(js_err)
    }

    /// Inserts a blank page of `width` x `height` points before the 0-based `index` (or at the
    /// end when `index` equals `page_count`), updates `page_order` and renderer state, and returns
    /// the newly assigned stable page number.
    pub fn insert_blank_page(
        &mut self,
        index: usize,
        width: f32,
        height: f32,
    ) -> Result<usize, JsError> {
        let (edited, number) = self
            .edits
            .insert_blank_page(&mut self.overlay, index, Size::new(width, height))
            .map_err(js_err)?;
        self.show_all(edited).map_err(js_value_to_err)?;
        usize::try_from(number).map_err(js_err)
    }
}

impl WebDocument {
    /// Reads what a page draws now, or the form on it that `target` leads to.
    fn content(&self, page: u32, target: &WebContentTarget) -> Result<PageContent, JsValue> {
        let content = if target.form.is_empty() {
            self.renderer.content(page)
        } else {
            self.edits.form_content(page, target)
        };
        content.map_err(error)
    }

    /// Shows the pages after copies were added, and describes the copies as JSON.
    fn show_added(&mut self, added: AddedPages) -> Result<String, JsValue> {
        let AddedPages { edited, copies } = added;
        self.show_all(edited)?;
        copies.to_json().map_err(error)
    }

    /// Shows pages as they are after a step, and returns the numbers of those to render again,
    /// in ascending order.
    fn show_all(&mut self, edited: EditedPages) -> Result<Vec<u32>, JsValue> {
        let EditedPages {
            content,
            annotations,
            restored,
            order,
            layers: _,
        } = edited;
        let mut pages = BTreeSet::from_iter(annotations);
        pages.extend(restored);
        for page in content {
            pages.insert(self.show(page)?);
        }
        if let Some(order) = order {
            self.arrange(&order)?;
        }
        Ok(pages.into_iter().collect())
    }

    /// Shows a page as it is after a change, and returns its number. The page has to be mounted
    /// again if it is placed in another way.
    fn show(&mut self, edited: EditedPage) -> Result<u32, JsValue> {
        self.content_revision = self
            .content_revision
            .checked_add(1)
            .ok_or_else(|| error("content revision overflow"))?;
        let EditedPage { number, page } = edited;
        let is_moved = self.viewports.get(&number).is_some_and(|mounted| {
            let mounted = mounted.page();
            page.page()
                .viewport(None, mounted.device_size())
                .is_ok_and(|now| now.page_to_device() != mounted.page_to_device())
        });
        if is_moved {
            self.viewports.remove(&number);
            self.overlay.remove_page(number);
        }
        self.renderer.revise_page(number, page).map_err(error)?;
        Ok(number)
    }

    /// Orders the pages as in `order`, and releases those that were removed.
    fn arrange(&mut self, order: &PageOrder) -> Result<(), JsValue> {
        self.selection
            .set_page_order(order.numbers())
            .map_err(error)?;
        let removed = self.viewports.keys().filter(|page| !order.contains(**page));
        for page in removed.copied().collect::<Vec<_>>() {
            self.evict_page(page)?;
        }
        Ok(())
    }

    /// The areas of the selected text on each page, in page space.
    fn selected_areas(&self) -> Result<Vec<PageTextArea>, JsValue> {
        let mut areas = Vec::new();
        for lines in self.selection.selected_lines().map_err(error)? {
            // A page that is placed in another way now is not mounted until it is rendered.
            self.viewport(lines.page)?;
            // It can be mounted in another size than its text was recorded in.
            let viewport = self
                .page(lines.page)?
                .viewport(None, lines.device_size)
                .map_err(error)?;
            areas.push(PageTextArea {
                page: lines.page,
                quads: lines.page_quads(&viewport).map_err(error)?,
            });
        }
        Ok(areas)
    }

    /// Describes places in the document as it is now.
    fn destinations(&self) -> DestinationMapper<'_> {
        DestinationMapper {
            order: self.edits.page_order(),
            renderer: &self.renderer,
        }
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
        canvas: WebCanvas,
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

/// Converts a rendering diagnostic into the JavaScript exception boundary.
fn error(value: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&value.to_string())
}

/// Converts any displayable error into a JavaScript `Error`.
fn js_err(value: impl std::fmt::Display) -> JsError {
    JsError::new(&value.to_string())
}

/// Converts an internal `JsValue` error into a `JsError`.
fn js_value_to_err(value: JsValue) -> JsError {
    let message = value
        .as_string()
        .unwrap_or_else(|| "browser document operation failed".to_owned());
    JsError::new(&message)
}
