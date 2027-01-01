//! The family and style of a font, as its name and descriptor state them.

use crate::{Standard14Font, flags::FontFlags, pdf_font_spec::PdfFontSpec};

/// How heavy the strokes of a font are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontWeight {
    /// That of ordinary text.
    Regular,
    /// Bold, or heavier.
    Bold,
}

/// What tells the fonts of a family apart from each other and from others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontStyle {
    /// The name of the family, in small letters and digits only.
    pub family: String,
    /// The weight.
    pub weight: FontWeight,
    /// Whether it is slanted.
    pub is_italic: bool,
}

/// The parts of font names that state a bold weight.
const BOLD_WORDS: [&str; 6] = [
    "semibold",
    "demibold",
    "extrabold",
    "bold",
    "black",
    "heavy",
];
/// The parts that state a slant.
const ITALIC_WORDS: [&str; 3] = ["italic", "oblique", "slanted"];
/// The parts that say nothing about the family. Those of a foundry come before those in them.
const OTHER_WORDS: [&str; 4] = ["regular", "psmt", "ps", "mt"];

impl FontStyle {
    /// Reads the font name `name`, which can start with the prefix of a subset.
    fn of_name(name: &[u8]) -> Self {
        let name = String::from_utf8_lossy(name);
        let name = match name.split_once('+') {
            Some((prefix, name)) if prefix.len() == 6 => name,
            _ => &name,
        };
        // The style mostly follows a separator. Without one, as in `TimesBold`, it is part of the
        // name.
        let (family, style) = name.split_once(['-', ',']).unwrap_or((name, ""));
        let mut family = family.to_ascii_lowercase();
        let style = style.to_ascii_lowercase();
        let mut states = |words: &[&str]| {
            let mut is_stated = false;
            for word in words {
                is_stated |= style.contains(word);
                if let Some(rest) = family.strip_suffix(word).filter(|rest| !rest.is_empty()) {
                    family.truncate(rest.len());
                    is_stated = true;
                }
            }
            is_stated
        };
        states(&OTHER_WORDS);
        let is_italic = states(&ITALIC_WORDS);
        let is_bold = states(&BOLD_WORDS);
        family.retain(|character| character.is_ascii_alphanumeric());
        Self {
            family,
            weight: if is_bold {
                FontWeight::Bold
            } else {
                FontWeight::Regular
            },
            is_italic,
        }
    }
}

impl PdfFontSpec {
    /// The family and style that the name of the font states, or else its descriptor.
    #[must_use]
    pub fn style(&self) -> FontStyle {
        let (name, flags) = match self {
            Self::Type0(font) => (&font.base_font, font.descendant.descriptor.flags),
            Self::Simple(font) => (&font.base_font, font.descriptor.flags),
            Self::Type3(font) => (&font.base_font, FontFlags::empty()),
        };
        let mut style = FontStyle::of_name(name);
        if flags.contains(FontFlags::FORCE_BOLD) {
            style.weight = FontWeight::Bold;
        }
        style.is_italic |= flags.contains(FontFlags::ITALIC);
        style
    }
}

impl Standard14Font {
    /// The font of the same family in another style. The symbol fonts have only one.
    #[must_use]
    pub fn in_style(self, weight: FontWeight, is_italic: bool) -> Self {
        let [regular, bold, italic, both] = match self {
            Self::TimesRoman | Self::TimesBold | Self::TimesItalic | Self::TimesBoldItalic => [
                Self::TimesRoman,
                Self::TimesBold,
                Self::TimesItalic,
                Self::TimesBoldItalic,
            ],
            Self::Helvetica
            | Self::HelveticaBold
            | Self::HelveticaOblique
            | Self::HelveticaBoldOblique => [
                Self::Helvetica,
                Self::HelveticaBold,
                Self::HelveticaOblique,
                Self::HelveticaBoldOblique,
            ],
            Self::Courier | Self::CourierBold | Self::CourierOblique | Self::CourierBoldOblique => {
                [
                    Self::Courier,
                    Self::CourierBold,
                    Self::CourierOblique,
                    Self::CourierBoldOblique,
                ]
            }
            Self::Symbol | Self::ZapfDingbats => return self,
        };
        match weight {
            FontWeight::Regular if is_italic => italic,
            FontWeight::Regular => regular,
            FontWeight::Bold if is_italic => both,
            FontWeight::Bold => bold,
        }
    }
}
