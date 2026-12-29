//! Encoding of the style of an annotation, the counterpart of `source_style`.

use pdf_graphics::AlphaConstant;
use pdf_object_writer::{DictionaryEncoder, ObjectWriteResult, ToPdfEntries};

use crate::{
    encode_styles::{AnnotationColor, BorderArray, BorderStyleDictionary},
    kind::AnnotationKind,
    style::ResolvedStyle,
};

/// The opacity, colors and border of a style, which each kind of annotation keeps in
/// different entries.
///
/// The style of text and the colors of a widget are not included: they are part of entries
/// that also state a font or a caption.
pub struct StyleEntries<'a> {
    /// The style.
    pub style: &'a ResolvedStyle,
    /// The kind of the annotation it belongs to.
    pub kind: &'a AnnotationKind,
}

impl ToPdfEntries for StyleEntries<'_> {
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        let Self { style, kind } = self;
        let opacity = AlphaConstant::new(style.opacity);
        if opacity != AlphaConstant::OPAQUE {
            dictionary.entry(b"CA", &opacity.value())?;
        }
        match kind {
            AnnotationKind::Square
            | AnnotationKind::Circle
            | AnnotationKind::Line(_)
            | AnnotationKind::Polygon(_)
            | AnnotationKind::PolyLine(_) => {
                dictionary.entry(b"C", &AnnotationColor(style.color))?;
                dictionary.optional(b"IC", style.background.map(AnnotationColor))?;
                dictionary.entry(b"BS", &BorderStyleDictionary(style))
            }
            AnnotationKind::Ink(_) => {
                dictionary.entry(b"C", &AnnotationColor(style.color))?;
                dictionary.entry(b"BS", &BorderStyleDictionary(style))
            }
            // The text color is part of the default appearance.
            AnnotationKind::FreeText(_) => {
                dictionary.optional(b"C", style.background.map(AnnotationColor))?;
                dictionary.entry(b"Border", &BorderArray(style))
            }
            AnnotationKind::Widget(_) => dictionary.entry(b"BS", &BorderStyleDictionary(style)),
            AnnotationKind::Link(_) => {
                let color = style.border_color.unwrap_or(style.color);
                dictionary.entry(b"C", &AnnotationColor(color))?;
                dictionary.entry(b"Border", &BorderArray(style))
            }
            _ => {
                dictionary.entry(b"C", &AnnotationColor(style.color))?;
                dictionary.entry(b"Border", &BorderArray(style))
            }
        }
    }
}
