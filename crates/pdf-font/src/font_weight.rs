//! The weights of the standard fonts.

use crate::Standard14Font;

/// How heavy the strokes of a font are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontWeight {
    /// That of ordinary text.
    Regular,
    /// Bold, or heavier.
    Bold,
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
