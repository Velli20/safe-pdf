//! The predefined CJK character collections.

use crate::font::FontFace;

/// A character collection that Adobe defines for Chinese, Japanese or Korean fonts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CjkCollection {
    /// Japanese.
    Japan1,
    /// Simplified Chinese.
    Gb1,
    /// Traditional Chinese.
    Cns1,
    /// Korean.
    Korea1,
}

impl CjkCollection {
    /// The collection that the `/Ordering` of a CID font names, if it is one of them.
    #[must_use]
    pub fn from_ordering(ordering: &[u8]) -> Option<Self> {
        match ordering {
            b"Japan1" => Some(Self::Japan1),
            b"GB1" => Some(Self::Gb1),
            b"CNS1" => Some(Self::Cns1),
            b"Korea1" => Some(Self::Korea1),
            _ => None,
        }
    }

    /// Whether `face` is made for text of this collection: it has common characters that fonts
    /// for the other ones often lack.
    #[must_use]
    pub fn is_covered_by(self, face: &dyn FontFace) -> bool {
        let typical = match self {
            Self::Japan1 => ['\u{306E}', '\u{8FBC}', '\u{50CD}'],
            Self::Gb1 => ['\u{4EEC}', '\u{8FD9}', '\u{56FD}'],
            Self::Cns1 => ['\u{5011}', '\u{9019}', '\u{9EBC}'],
            Self::Korea1 => ['\u{D55C}', '\u{AE00}', '\u{C774}'],
        };
        typical
            .into_iter()
            .all(|character| face.glyph_for_char(character).is_some())
    }
}
