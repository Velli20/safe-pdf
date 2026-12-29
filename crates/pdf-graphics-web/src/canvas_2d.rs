//! Canvas 2D as page elements and canvases without a page both offer it.
//!
//! Members are looked up on the object itself and not on a class, since a worker has no
//! `HTMLCanvasElement` or `CanvasRenderingContext2D`. Only what both kinds have is declared.

use wasm_bindgen::prelude::*;
use web_sys::{
    CanvasWindingRule, DomMatrix2dInit, HtmlCanvasElement, ImageData, OffscreenCanvas, Path2d,
};

#[wasm_bindgen]
extern "C" {
    /// A canvas to draw on: an `HTMLCanvasElement`, or an `OffscreenCanvas`, which a worker can
    /// use too.
    #[wasm_bindgen(typescript_type = "HTMLCanvasElement | OffscreenCanvas")]
    #[derive(Clone, Debug, PartialEq)]
    pub type WebCanvas;

    #[wasm_bindgen(method, structural, getter)]
    pub(crate) fn width(this: &WebCanvas) -> u32;

    #[wasm_bindgen(method, structural, setter)]
    pub(crate) fn set_width(this: &WebCanvas, width: u32);

    #[wasm_bindgen(method, structural, getter)]
    pub(crate) fn height(this: &WebCanvas) -> u32;

    #[wasm_bindgen(method, structural, setter)]
    pub(crate) fn set_height(this: &WebCanvas, height: u32);

    /// Returns the context of the kind `id`, which has to be `2d`, or `None` when the canvas
    /// already has one of another kind.
    #[wasm_bindgen(catch, method, structural, js_name = getContext)]
    pub(crate) fn get_context(this: &WebCanvas, id: &str)
    -> Result<Option<CanvasContext>, JsValue>;

    /// The two-dimensional drawing context of a [`WebCanvas`].
    #[derive(Clone, Debug)]
    pub(crate) type CanvasContext;

    #[wasm_bindgen(method, structural)]
    pub(crate) fn save(this: &CanvasContext);

    #[wasm_bindgen(method, structural)]
    pub(crate) fn restore(this: &CanvasContext);

    #[wasm_bindgen(catch, method, structural)]
    pub(crate) fn transform(
        this: &CanvasContext,
        a: f64,
        b: f64,
        c: f64,
        d: f64,
        e: f64,
        f: f64,
    ) -> Result<(), JsValue>;

    #[wasm_bindgen(catch, method, structural, js_name = setTransform)]
    pub(crate) fn set_transform(
        this: &CanvasContext,
        a: f64,
        b: f64,
        c: f64,
        d: f64,
        e: f64,
        f: f64,
    ) -> Result<(), JsValue>;

    #[wasm_bindgen(method, structural, js_name = clip)]
    pub(crate) fn clip_path(this: &CanvasContext, path: &Path2d, rule: CanvasWindingRule);

    #[wasm_bindgen(method, structural, js_name = fill)]
    pub(crate) fn fill_path(this: &CanvasContext, path: &Path2d, rule: CanvasWindingRule);

    #[wasm_bindgen(method, structural, js_name = stroke)]
    pub(crate) fn stroke_path(this: &CanvasContext, path: &Path2d);

    #[wasm_bindgen(catch, method, structural, js_name = drawImage)]
    pub(crate) fn draw_canvas(
        this: &CanvasContext,
        canvas: &WebCanvas,
        x: f64,
        y: f64,
    ) -> Result<(), JsValue>;

    #[wasm_bindgen(catch, method, structural, js_name = drawImage)]
    pub(crate) fn draw_canvas_sized(
        this: &CanvasContext,
        canvas: &WebCanvas,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    ) -> Result<(), JsValue>;

    #[wasm_bindgen(catch, method, structural, js_name = createPattern)]
    pub(crate) fn create_pattern(
        this: &CanvasContext,
        canvas: &WebCanvas,
        repetition: &str,
    ) -> Result<Option<Pattern>, JsValue>;

    #[wasm_bindgen(catch, method, structural, js_name = getImageData)]
    pub(crate) fn get_image_data(
        this: &CanvasContext,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    ) -> Result<ImageData, JsValue>;

    #[wasm_bindgen(catch, method, structural, js_name = putImageData)]
    pub(crate) fn put_image_data(
        this: &CanvasContext,
        data: &ImageData,
        x: f64,
        y: f64,
    ) -> Result<(), JsValue>;

    #[wasm_bindgen(method, structural, setter, js_name = fillStyle)]
    pub(crate) fn set_fill_color(this: &CanvasContext, css: &str);

    #[wasm_bindgen(method, structural, setter, js_name = fillStyle)]
    pub(crate) fn set_fill_pattern(this: &CanvasContext, pattern: &Pattern);

    #[wasm_bindgen(method, structural, setter, js_name = strokeStyle)]
    pub(crate) fn set_stroke_color(this: &CanvasContext, css: &str);

    #[wasm_bindgen(method, structural, setter, js_name = strokeStyle)]
    pub(crate) fn set_stroke_pattern(this: &CanvasContext, pattern: &Pattern);

    #[wasm_bindgen(method, structural, setter, js_name = globalAlpha)]
    pub(crate) fn set_global_alpha(this: &CanvasContext, alpha: f64);

    #[wasm_bindgen(catch, method, structural, setter, js_name = globalCompositeOperation)]
    pub(crate) fn set_global_composite_operation(
        this: &CanvasContext,
        operation: &str,
    ) -> Result<(), JsValue>;

    #[wasm_bindgen(method, structural, setter, js_name = imageSmoothingEnabled)]
    pub(crate) fn set_image_smoothing_enabled(this: &CanvasContext, enabled: bool);

    #[wasm_bindgen(method, structural, setter, js_name = lineWidth)]
    pub(crate) fn set_line_width(this: &CanvasContext, width: f64);

    #[wasm_bindgen(method, structural, setter, js_name = lineCap)]
    pub(crate) fn set_line_cap(this: &CanvasContext, cap: &str);

    #[wasm_bindgen(method, structural, setter, js_name = lineJoin)]
    pub(crate) fn set_line_join(this: &CanvasContext, join: &str);

    #[wasm_bindgen(method, structural, setter, js_name = miterLimit)]
    pub(crate) fn set_miter_limit(this: &CanvasContext, limit: f64);

    #[wasm_bindgen(method, structural, setter, js_name = lineDashOffset)]
    pub(crate) fn set_line_dash_offset(this: &CanvasContext, offset: f64);

    #[wasm_bindgen(catch, method, structural, js_name = setLineDash)]
    pub(crate) fn set_line_dash(
        this: &CanvasContext,
        segments: &js_sys::Array,
    ) -> Result<(), JsValue>;

    /// The pixels of a canvas as a fill or stroke style.
    #[derive(Clone, Debug)]
    pub(crate) type Pattern;

    #[wasm_bindgen(catch, method, structural, js_name = setTransform)]
    pub(crate) fn set_transform(this: &Pattern, matrix: &DomMatrix2dInit) -> Result<(), JsValue>;
}

impl From<HtmlCanvasElement> for WebCanvas {
    fn from(canvas: HtmlCanvasElement) -> Self {
        canvas.unchecked_into()
    }
}

impl From<OffscreenCanvas> for WebCanvas {
    fn from(canvas: OffscreenCanvas) -> Self {
        canvas.unchecked_into()
    }
}
