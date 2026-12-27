use pdf_font::pdf_font_handle::PdfFontHandle;
use pdf_resources::resources::Resources;
use pdf_text_engine::{text_position::TextPosition, text_style::TextStyle};
use std::sync::Arc;

/// PDF text state retained by the canvas around engine layout calls.
#[derive(Clone, Default)]
pub(crate) struct TextState {
    pub(crate) position: TextPosition,
    pub(crate) style: TextStyle,
    /// Shared so saving the graphics state costs one reference count.
    pub(crate) font: Option<Arc<PdfFontHandle>>,
    pub(crate) resources: Option<Arc<Resources>>,
}
