//! Standard 14 PDF font identities.

use std::borrow::Cow;

use crate::flags::FontFlags;
use crate::standard14_widths::{
    HELVETICA_BOLD_WIDTHS, HELVETICA_WIDTHS, SYMBOL_WIDTHS, TIMES_BOLD_ITALIC_WIDTHS,
    TIMES_BOLD_WIDTHS, TIMES_ITALIC_WIDTHS, TIMES_ROMAN_WIDTHS, ZAPF_DINGBATS_WIDTHS,
};

/// Advance width, in 1/1000 em, of every glyph in the monospaced Courier family.
const COURIER_WIDTH: f32 = 600.0;

/// Standard 14 identity used when a PDF omits an embedded program.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Standard14Font {
    /// Times Roman.
    TimesRoman,
    /// Times bold.
    TimesBold,
    /// Times italic.
    TimesItalic,
    /// Times bold italic.
    TimesBoldItalic,
    /// Helvetica.
    #[default]
    Helvetica,
    /// Helvetica bold.
    HelveticaBold,
    /// Helvetica oblique.
    HelveticaOblique,
    /// Helvetica bold oblique.
    HelveticaBoldOblique,
    /// Courier.
    Courier,
    /// Courier bold.
    CourierBold,
    /// Courier oblique.
    CourierOblique,
    /// Courier bold oblique.
    CourierBoldOblique,
    /// Symbol.
    Symbol,
    /// Zapf Dingbats.
    ZapfDingbats,
}

impl std::fmt::Display for Standard14Font {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self {
            Self::TimesRoman => "Times-Roman",
            Self::TimesBold => "Times-Bold",
            Self::TimesItalic => "Times-Italic",
            Self::TimesBoldItalic => "Times-BoldItalic",
            Self::Helvetica => "Helvetica",
            Self::HelveticaBold => "Helvetica-Bold",
            Self::HelveticaOblique => "Helvetica-Oblique",
            Self::HelveticaBoldOblique => "Helvetica-BoldOblique",
            Self::Courier => "Courier",
            Self::CourierBold => "Courier-Bold",
            Self::CourierOblique => "Courier-Oblique",
            Self::CourierBoldOblique => "Courier-BoldOblique",
            Self::Symbol => "Symbol",
            Self::ZapfDingbats => "ZapfDingbats",
        };
        formatter.write_str(name)
    }
}

/// Returns the bundled CFF substitute for a Standard 14 identity.
///
/// These are name-keyed CFF programs for the Standard 14 fonts, licensed under
/// `assets/LICENSE_FOXIT`. Their glyph set covers Western Latin, so characters outside it
/// fall back to the bundled Noto Sans CJK face.
#[must_use]
pub fn fallback_font_bytes(font: Standard14Font) -> &'static [u8] {
    match font {
        Standard14Font::Courier => include_bytes!("../../pdf-font/assets/FoxitFixed.cff"),
        Standard14Font::CourierBold => include_bytes!("../../pdf-font/assets/FoxitFixedBold.cff"),
        Standard14Font::CourierOblique => {
            include_bytes!("../../pdf-font/assets/FoxitFixedItalic.cff")
        }
        Standard14Font::CourierBoldOblique => {
            include_bytes!("../../pdf-font/assets/FoxitFixedBoldItalic.cff")
        }
        Standard14Font::Helvetica => include_bytes!("../../pdf-font/assets/FoxitSans.cff"),
        Standard14Font::HelveticaBold => include_bytes!("../../pdf-font/assets/FoxitSansBold.cff"),
        Standard14Font::HelveticaOblique => {
            include_bytes!("../../pdf-font/assets/FoxitSansItalic.cff")
        }
        Standard14Font::HelveticaBoldOblique => {
            include_bytes!("../../pdf-font/assets/FoxitSansBoldItalic.cff")
        }
        Standard14Font::TimesRoman => include_bytes!("../../pdf-font/assets/FoxitSerif.cff"),
        Standard14Font::TimesBold => include_bytes!("../../pdf-font/assets/FoxitSerifBold.cff"),
        Standard14Font::TimesItalic => include_bytes!("../../pdf-font/assets/FoxitSerifItalic.cff"),
        Standard14Font::TimesBoldItalic => {
            include_bytes!("../../pdf-font/assets/FoxitSerifBoldItalic.cff")
        }
        Standard14Font::Symbol => include_bytes!("../../pdf-font/assets/FoxitSymbol.cff"),
        Standard14Font::ZapfDingbats => include_bytes!("../../pdf-font/assets/FoxitDingbats.cff"),
    }
}

/// Selects a Standard 14 identity from a best-effort BaseFont hint and fallback flags.
pub(crate) fn select(base_font: Option<&[u8]>, flags: FontFlags) -> Standard14Font {
    base_font
        .and_then(from_base_font_name)
        .unwrap_or_else(|| from_flags(flags))
}

/// Matches a PDF base-font name or common alias to a Standard 14 identity, ignoring a subset
/// prefix and any spaces in the name.
#[must_use]
pub fn from_base_font_name(name: &[u8]) -> Option<Standard14Font> {
    let name = name
        .iter()
        .position(|byte| *byte == b'+')
        .and_then(|position| name.get(position.saturating_add(1)..))
        .unwrap_or(name);
    let name = if name.contains(&b' ') {
        Cow::Owned(name.iter().copied().filter(|byte| *byte != b' ').collect())
    } else {
        Cow::Borrowed(name)
    };
    match name.as_ref() {
        b"Courier" | b"CourierNew" | b"CourierNewPSMT" => Some(Standard14Font::Courier),
        b"Courier-Bold" | b"CourierNew,Bold" | b"CourierNewPS-BoldMT" => {
            Some(Standard14Font::CourierBold)
        }
        b"Courier-Oblique"
        | b"Courier-Italic"
        | b"CourierNew,Italic"
        | b"CourierNewPS-ItalicMT" => Some(Standard14Font::CourierOblique),
        b"Courier-BoldOblique"
        | b"Courier-BoldItalic"
        | b"CourierNew,BoldItalic"
        | b"CourierNewPS-BoldItalicMT" => Some(Standard14Font::CourierBoldOblique),
        b"Helvetica" | b"ArialMT" | b"Arial" | b"ArialUnicodeMS" | b"CenturyGothic"
        | b"Verdana" => Some(Standard14Font::Helvetica),
        b"Helvetica-Bold"
        | b"Arial-BoldMT"
        | b"Arial,Bold"
        | b"ArialUnicodeMS,Bold"
        | b"ArialUnicodeMS-Bold"
        | b"ArialBlack"
        | b"ArialBlack,Bold"
        | b"ArialBlack-Bold"
        | b"CenturyGothic,Bold"
        | b"CenturyGothic-Bold"
        | b"Verdana,Bold"
        | b"Verdana-Bold" => Some(Standard14Font::HelveticaBold),
        b"Helvetica-Oblique"
        | b"Helvetica-Italic"
        | b"Arial-ItalicMT"
        | b"Arial,Italic"
        | b"ArialUnicodeMS,Italic"
        | b"ArialUnicodeMS-Italic"
        | b"CenturyGothic,Italic"
        | b"CenturyGothic-Italic"
        | b"Verdana,Italic"
        | b"Verdana-Italic" => Some(Standard14Font::HelveticaOblique),
        b"Helvetica-BoldOblique"
        | b"Helvetica-BoldItalic"
        | b"Arial-BoldItalicMT"
        | b"Arial,BoldItalic"
        | b"ArialUnicodeMS,BoldItalic"
        | b"ArialUnicodeMS-BoldItalic"
        | b"ArialBlack,Italic"
        | b"ArialBlack-Italic"
        | b"ArialBlack,BoldItalic"
        | b"ArialBlack-BoldItalic"
        | b"CenturyGothic,BoldItalic"
        | b"CenturyGothic-BoldItalic"
        | b"Verdana,BoldItalic"
        | b"Verdana-BoldItalic" => Some(Standard14Font::HelveticaBoldOblique),
        b"Times-Roman" | b"TimesNewRomanPSMT" | b"TimesNewRoman" | b"TimesNewRomanPS" => {
            Some(Standard14Font::TimesRoman)
        }
        b"Times-Bold" | b"TimesNewRomanPS-BoldMT" | b"TimesNewRoman,Bold" => {
            Some(Standard14Font::TimesBold)
        }
        b"Times-Italic" | b"TimesNewRomanPS-ItalicMT" | b"TimesNewRoman,Italic" => {
            Some(Standard14Font::TimesItalic)
        }
        b"Times-BoldItalic" | b"TimesNewRomanPS-BoldItalicMT" | b"TimesNewRoman,BoldItalic" => {
            Some(Standard14Font::TimesBoldItalic)
        }
        b"Symbol" | b"SymbolMT" => Some(Standard14Font::Symbol),
        b"ZapfDingbats" | b"Wingdings" | b"Wingdings-Regular" => Some(Standard14Font::ZapfDingbats),
        _ => None,
    }
}

/// Chooses the serif or sans text face whose style matches descriptor flags: serif, italic
/// and force bold. Fixed pitch and symbolic fonts keep a proportional text face, as other
/// viewers draw an unknown font that declares them.
pub(crate) fn from_flags(flags: FontFlags) -> Standard14Font {
    let bold = flags.contains(FontFlags::FORCE_BOLD);
    let italic = flags.contains(FontFlags::ITALIC);
    if flags.contains(FontFlags::SERIF) {
        return match (bold, italic) {
            (true, true) => Standard14Font::TimesBoldItalic,
            (true, false) => Standard14Font::TimesBold,
            (false, true) => Standard14Font::TimesItalic,
            (false, false) => Standard14Font::TimesRoman,
        };
    }
    match (bold, italic) {
        (true, true) => Standard14Font::HelveticaBoldOblique,
        (true, false) => Standard14Font::HelveticaBold,
        (false, true) => Standard14Font::HelveticaOblique,
        (false, false) => Standard14Font::Helvetica,
    }
}

/// The generic family a Standard 14 font belongs to, for presenting text in a host face.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GenericFontFamily {
    /// Proportional faces with serifs: the Times family.
    Serif,
    /// Proportional faces without serifs: Helvetica, and the symbol fonts.
    SansSerif,
    /// Fixed-pitch faces: the Courier family.
    Monospace,
}

/// Matches the abbreviated font resource names interactive forms conventionally give the
/// Standard 14 fonts in their default resources.
fn from_form_resource_name(name: &[u8]) -> Option<Standard14Font> {
    match name {
        b"Helv" => Some(Standard14Font::Helvetica),
        b"HeBo" => Some(Standard14Font::HelveticaBold),
        b"Cour" => Some(Standard14Font::Courier),
        b"CoBo" => Some(Standard14Font::CourierBold),
        b"TiRo" => Some(Standard14Font::TimesRoman),
        b"TiBo" => Some(Standard14Font::TimesBold),
        b"Symb" => Some(Standard14Font::Symbol),
        b"ZaDb" => Some(Standard14Font::ZapfDingbats),
        _ => None,
    }
}

impl Standard14Font {
    /// The font a `Tf` operand selects when no resources define the font resource `name`:
    /// the Standard 14 font the name or its conventional form resource name names, or
    /// Helvetica, as other viewers draw it.
    #[must_use]
    pub fn for_missing_resource(name: &[u8]) -> Self {
        from_form_resource_name(name)
            .or_else(|| from_base_font_name(name))
            .unwrap_or(Self::Helvetica)
    }

    /// The generic family of this font: Times is serif, Courier monospace, and the rest
    /// sans-serif.
    #[must_use]
    pub fn generic_family(self) -> GenericFontFamily {
        match self {
            Self::TimesRoman | Self::TimesBold | Self::TimesItalic | Self::TimesBoldItalic => {
                GenericFontFamily::Serif
            }
            Self::Courier | Self::CourierBold | Self::CourierOblique | Self::CourierBoldOblique => {
                GenericFontFamily::Monospace
            }
            Self::Helvetica
            | Self::HelveticaBold
            | Self::HelveticaOblique
            | Self::HelveticaBoldOblique
            | Self::Symbol
            | Self::ZapfDingbats => GenericFontFamily::SansSerif,
        }
    }

    /// Returns whether the TrueType core font behind this identity, such as Arial for Helvetica,
    /// keeps the standard Macintosh glyph order. The symbol fonts do not.
    #[must_use]
    pub fn has_standard_glyph_order(self) -> bool {
        !matches!(self, Self::Symbol | Self::ZapfDingbats)
    }

    /// Returns the advance width, in 1/1000 em, of a named glyph in this font's AFM metrics.
    ///
    /// Courier is monospaced, so every glyph name is 600 units wide. Other fonts return `None`
    /// for names missing from their AFM.
    #[must_use]
    pub fn glyph_width(self, name: &[u8]) -> Option<f32> {
        let table = match self {
            Self::TimesRoman => TIMES_ROMAN_WIDTHS,
            Self::TimesBold => TIMES_BOLD_WIDTHS,
            Self::TimesItalic => TIMES_ITALIC_WIDTHS,
            Self::TimesBoldItalic => TIMES_BOLD_ITALIC_WIDTHS,
            Self::Helvetica | Self::HelveticaOblique => HELVETICA_WIDTHS,
            Self::HelveticaBold | Self::HelveticaBoldOblique => HELVETICA_BOLD_WIDTHS,
            Self::Courier | Self::CourierBold | Self::CourierOblique | Self::CourierBoldOblique => {
                return Some(COURIER_WIDTH);
            }
            Self::Symbol => SYMBOL_WIDTHS,
            Self::ZapfDingbats => ZAPF_DINGBATS_WIDTHS,
        };
        table
            .binary_search_by_key(&name, |&(glyph, _)| glyph)
            .ok()
            .and_then(|index| table.get(index))
            .map(|&(_, width)| width)
    }
}
