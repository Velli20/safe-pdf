//! The fonts viewers draw changed text with.
//!
//! Embedded fonts are subset to the text drawn, so they cannot show what a user types.
//! Default appearances name one of the fonts every viewer has instead.

use pdf_annotation_core::{fields::FieldKind, style::ResolvedStyle};
use pdf_content_stream_operators::variants::PdfOperatorVariant;
use pdf_font::{GenericFontFamily, Standard14Font};
use pdf_graphics::color::Color;
use pdf_object_reader::{
    object_variant::ObjectVariant, pdf_name::PdfName, pdf_string::PdfString,
    string_kind::StringKind,
};

use crate::{
    content_builder::ContentBuilder, dictionary_encoder::DictionaryEncoder,
    object_store::ObjectStore, object_write_error::ObjectWriteResult, to_pdf_object::ToPdfObject,
};

/// A font every viewer has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum FormFont {
    /// Helvetica.
    SansSerif,
    /// Times.
    Serif,
    /// Courier.
    Monospace,
    /// Zapf Dingbats, for the marks of checkboxes and radio buttons.
    Dingbats,
}

impl FormFont {
    /// The font closest to the family of `style`.
    pub(crate) fn of_text(style: &ResolvedStyle) -> Self {
        let family = match style.font_family.as_str() {
            "serif" => GenericFontFamily::Serif,
            "monospace" => GenericFontFamily::Monospace,
            name => Standard14Font::for_missing_resource(name.as_bytes()).generic_family(),
        };
        match family {
            GenericFontFamily::Serif => Self::Serif,
            GenericFontFamily::SansSerif => Self::SansSerif,
            GenericFontFamily::Monospace => Self::Monospace,
        }
    }

    /// The font of a widget with the style `style` that displays a field of the kind `field`.
    pub(crate) fn of_field(field: &FieldKind, style: &ResolvedStyle) -> Self {
        match field {
            FieldKind::Checkbox(_) | FieldKind::CheckboxGroup(_) | FieldKind::Radio(_) => {
                Self::Dingbats
            }
            _ => Self::of_text(style),
        }
    }

    /// The size of the font in a widget with the style `style`. Zero makes marks fit.
    pub(crate) fn default_size(self, style: &ResolvedStyle) -> f32 {
        match self {
            Self::Dingbats => 0.0,
            Self::SansSerif | Self::Serif | Self::Monospace => style.font_size,
        }
    }

    /// The name forms conventionally give the font in their resources.
    pub(crate) fn resource_name(self) -> &'static [u8] {
        match self {
            Self::SansSerif => b"Helv",
            Self::Serif => b"TiRo",
            Self::Monospace => b"Cour",
            Self::Dingbats => b"ZaDb",
        }
    }

    /// The PostScript name of the font.
    fn base_font(self) -> &'static [u8] {
        match self {
            Self::SansSerif => b"Helvetica",
            Self::Serif => b"Times-Roman",
            Self::Monospace => b"Courier",
            Self::Dingbats => b"ZapfDingbats",
        }
    }
}

impl ToPdfObject for FormFont {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"Font");
        dictionary.name(b"Subtype", b"Type1");
        dictionary.name(b"BaseFont", self.base_font());
        if *self != Self::Dingbats {
            dictionary.name(b"Encoding", b"WinAnsiEncoding");
        }
        Ok(dictionary.finish())
    }
}

/// The operators that select the font and color of changed text.
pub(crate) struct DefaultAppearanceString {
    /// The font.
    pub(crate) font: FormFont,
    /// Its size.
    pub(crate) size: f32,
    /// The color.
    pub(crate) color: Color,
}

impl ToPdfObject for DefaultAppearanceString {
    fn to_pdf_object(&self, _objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let Color { r, g, b, .. } = self.color;
        let mut content = ContentBuilder::default();
        content.push(PdfOperatorVariant::SetFont {
            name: PdfName::from_bytes(self.font.resource_name()),
            size: self.size,
        });
        content.push(PdfOperatorVariant::SetRGBFill { r, g, b });
        let operators = content.encode()?;
        Ok(PdfString::from(
            operators.trim_ascii_end(),
            StringKind::Literal,
        ))
    }
}
