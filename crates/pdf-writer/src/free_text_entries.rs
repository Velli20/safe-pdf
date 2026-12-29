//! The text style and box of free text annotations.

use pdf_annotation_core::{encode_styles::EdgeInsets, style::ResolvedStyle};
use pdf_graphics::rect::Rect;
use pdf_object_writer::{DictionaryEncoder, ObjectWriteResult, ToPdfEntries};

use crate::form_font::{FormFont, VariableTextEntries};

/// The entries that say how free text looks and where its box is.
pub(crate) struct FreeTextEntries<'a> {
    /// The style of the text.
    pub(crate) style: &'a ResolvedStyle,
    /// The box of the text.
    pub(crate) bounds: Option<Rect>,
    /// The rectangle of the annotation, which includes a callout reaching beyond the box.
    pub(crate) rect: Rect,
}

impl ToPdfEntries for FreeTextEntries<'_> {
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        let Self {
            style,
            bounds,
            rect,
        } = self;
        let text = VariableTextEntries {
            font: FormFont::of_text(style),
            style,
        };
        text.describe(dictionary)?;
        let Some(bounds) = bounds.filter(|bounds| bounds != rect) else {
            return Ok(());
        };
        let insets = Rect {
            left: bounds.left - rect.left,
            top: rect.bottom - bounds.bottom,
            right: rect.right - bounds.right,
            bottom: bounds.top - rect.top,
        };
        dictionary.entry(b"RD", &EdgeInsets(insets))
    }
}
