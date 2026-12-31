//! Variable-text state decoded from source records: the `/DA` default appearance string
//! and the `/Q` quadding, which is also encoded here.
use crate::pdf_data::DefaultAppearance;
use crate::style::Alignment;
use pdf_content_stream::ContentStream;
use pdf_content_stream_operators::variants::PdfOperatorVariant;
use pdf_font::{GenericFontFamily, Standard14Font};
use pdf_graphics::color::Color;
use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ReadResult, object_variant::ObjectVariant,
};
use pdf_object_writer::{ObjectStore, ObjectWriteResult, ToPdfObject};
use std::sync::Arc;

/// The font size a `/DA` `Tf` requests.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum FontSizeRequest {
    /// A positive size in text space units.
    Fixed(f32),
    /// Zero: the size that fits the text in its box.
    Auto,
}

impl DefaultAppearance {
    /// Parses the `/DA` string `bytes` as content stream syntax.
    ///
    /// `Tf` and the device fill colors `g`, `rg` and `k` are read; an operator with
    /// malformed or non-finite operands is ignored, and the last valid occurrence of each
    /// wins. Parsing performs no resource access and does not panic.
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Self {
        ContentStream::parse(bytes)
            .operators
            .iter()
            .fold(Self::default(), |appearance, operator| {
                appearance.with_operator(operator)
            })
    }

    /// This appearance after `operator`, which replaces the font or color it selects.
    fn with_operator(self, operator: &PdfOperatorVariant) -> Self {
        match operator {
            PdfOperatorVariant::SetFont { name, size } if size.is_finite() => Self {
                font: Some(Arc::from(name.as_bytes())),
                font_size: Some(*size),
                ..self
            },
            PdfOperatorVariant::SetGrayFill { gray } => self.with_fill(&[*gray]),
            PdfOperatorVariant::SetRGBFill { r, g, b } => self.with_fill(&[*r, *g, *b]),
            PdfOperatorVariant::SetCMYKFill { c, m, y, k } => self.with_fill(&[*c, *m, *y, *k]),
            _ => self,
        }
    }

    /// This appearance filled with the device color `components` spell, when all are finite.
    fn with_fill(self, components: &[f32]) -> Self {
        let color = components
            .iter()
            .all(|component| component.is_finite())
            .then(|| Color::from_device_components(components))
            .flatten();
        Self {
            color: color.or(self.color),
            ..self
        }
    }

    /// The font size `Tf` requests; `None` when absent or negative.
    pub(crate) fn size_request(&self) -> Option<FontSizeRequest> {
        match self.font_size? {
            size if size > 0.0 => Some(FontSizeRequest::Fixed(size)),
            0.0 => Some(FontSizeRequest::Auto),
            _ => None,
        }
    }

    /// The CSS generic font family of the selected font, as a `Tf` naming a font no
    /// resources define draws it; an absent `Tf` uses sans-serif.
    pub(crate) fn generic_font_family(&self) -> &'static str {
        let family = self
            .font
            .as_deref()
            .map_or(GenericFontFamily::SansSerif, |name| {
                Standard14Font::for_missing_resource(name).generic_family()
            });
        match family {
            GenericFontFamily::Serif => "serif",
            GenericFontFamily::SansSerif => "sans-serif",
            GenericFontFamily::Monospace => "monospace",
        }
    }
}

/// Reads a `/DA` string and keeps the font and color it selects.
impl FromPdfObject for DefaultAppearance {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        Ok(Self::parse(&context.decode::<Arc<[u8]>>()?))
    }
}

/// Reads a `/Q` quadding code: 1 centers, 2 right-aligns, and any other code left-aligns.
impl FromPdfObject for Alignment {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        Ok(match context.decode::<i32>()? {
            1 => Self::Center,
            2 => Self::Right,
            _ => Self::Left,
        })
    }
}

impl ToPdfObject for Alignment {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        Ok(ObjectVariant::Integer(match self {
            Self::Left => 0,
            Self::Center => 1,
            Self::Right => 2,
        }))
    }
}
