use pdf_font::pdf_font_handle::PdfFontHandle;
use pdf_resources::resources::Resources;
use pdf_text_engine::text_state::TextState;
use std::sync::Arc;

/// PDF text state retained by the canvas around engine layout calls.
#[derive(Clone, Default)]
pub(crate) struct CanvasTextState {
    /// The position, size and spacing of text.
    pub(crate) text: TextState,
    /// The font, or `None` before one is selected.
    pub(crate) font: Option<SelectedFont>,
}

impl CanvasTextState {
    /// Selects `font` at `size`.
    pub(crate) fn select_font(&mut self, font: SelectedFont, size: f32) {
        self.font = Some(font);
        self.text.parameters.font_size = size;
    }
}

/// A font selected in the graphics state.
#[derive(Clone)]
pub(crate) struct SelectedFont {
    /// Shared so saving the graphics state costs one reference count.
    pub(crate) handle: Arc<PdfFontHandle>,
    /// The resources its Type 3 procedures use, if it has its own.
    pub(crate) resources: Option<Arc<Resources>>,
}
