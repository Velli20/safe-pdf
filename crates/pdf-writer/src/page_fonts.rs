//! The fonts that a page draws its text in.

use std::sync::Arc;

use pdf_content_stream_operators::variants::PdfOperatorVariant;
use pdf_font::{FontStyle, pdf_font_handle::PdfFontHandle};
use pdf_object_reader::pdf_name::PdfName;
use pdf_page_content::PageContent;

/// A font that a page draws text in.
#[derive(Clone)]
pub(crate) struct PageFont<'a> {
    /// The font.
    pub(crate) handle: &'a Arc<PdfFontHandle>,
    /// The name it has in the resources of the page.
    pub(crate) name: &'a PdfName,
    /// Its family and style.
    pub(crate) style: FontStyle,
}

impl<'a> PageFont<'a> {
    /// The fonts of the text in `content` that are selected by their name.
    pub(crate) fn list(content: &'a PageContent) -> Vec<Self> {
        let mut fonts: Vec<Self> = Vec::new();
        for object in &content.objects {
            let Some(font) = object.text().and_then(|text| text.font.as_ref()) else {
                continue;
            };
            let operator = content.stream.operators.get(font.operator);
            let Some(PdfOperatorVariant::SetFont { name, .. }) = operator else {
                continue;
            };
            if fonts.iter().all(|known| known.name != name) {
                fonts.push(Self {
                    handle: &font.handle,
                    name,
                    style: font.handle.spec().style(),
                });
            }
        }
        fonts
    }
}
