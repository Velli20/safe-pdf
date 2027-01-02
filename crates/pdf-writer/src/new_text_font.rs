//! What font new text is shown in.

use pdf_font::{Closeness, FontMatch, FontTraits, SubstituteFont, pdf_font_handle::PdfFontHandle};
use pdf_font_embedding::EmbeddedFont;
use pdf_text_engine::FallbackFont;

/// The font that part of new text is shown in, as
/// [`DocumentEditor::preview_fonts`](crate::DocumentEditor::preview_fonts) tells before a change.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct NewTextFont {
    /// The text.
    pub text: String,
    /// The name of the font that it should look like: that of the text around it, or the first one
    /// given for text that is added by itself.
    pub wanted: String,
    /// The name of the font that it is shown in.
    pub font: String,
    /// Where that font is from.
    pub origin: NewTextFontOrigin,
    /// How close it is to the one that is wanted, by what both state about themselves. Widths of
    /// characters are not compared for this.
    pub closeness: FontMatch,
    /// What this library draws for the font if the document does not embed it. Other programs can
    /// choose another one.
    pub substitute: Option<SubstituteFont>,
}

/// Where a font for new text is from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize),
    serde(rename_all = "snake_case")
)]
pub enum NewTextFontOrigin {
    /// It is that of the text around the new text.
    Text,
    /// It is another one of the page.
    Page,
    /// It was embedded for new text.
    Embedded,
    /// It is a standard font, which readers have.
    Standard,
    /// It is a fallback font of the font system, which gets embedded.
    Fallback,
}

impl NewTextFont {
    /// One for `text` that should look like `wanted` and is shown in the font `handle`.
    pub(crate) fn existing(
        text: &str,
        wanted: &FontTraits,
        handle: &PdfFontHandle,
        origin: NewTextFontOrigin,
    ) -> Self {
        let traits = handle.traits();
        Self {
            text: text.to_owned(),
            wanted: wanted.name.clone(),
            font: traits.name.clone(),
            origin,
            closeness: Closeness::new(wanted, traits, None).family,
            substitute: handle.substitute().cloned(),
        }
    }

    /// One for `text` that should look like `wanted` and is shown in the embedded font `font`.
    pub(crate) fn embedded(text: &str, wanted: &FontTraits, font: &EmbeddedFont) -> Self {
        let traits = font.program().traits();
        let closeness = traits
            .as_ref()
            .map(|traits| Closeness::new(wanted, traits, None).family);
        Self {
            text: text.to_owned(),
            wanted: wanted.name.clone(),
            font: traits.map_or_else(|| SubstituteFont::UNNAMED.to_owned(), |traits| traits.name),
            origin: NewTextFontOrigin::Embedded,
            closeness: closeness.unwrap_or(FontMatch::Different),
            substitute: None,
        }
    }

    /// One for `text` that should look like `wanted` and is shown in the fallback font `font`.
    pub(crate) fn fallback(text: &str, wanted: &FontTraits, font: &FallbackFont) -> Self {
        Self {
            text: text.to_owned(),
            wanted: wanted.name.clone(),
            font: font.description.name.clone(),
            origin: NewTextFontOrigin::Fallback,
            closeness: font.description.closeness,
            substitute: None,
        }
    }
}
