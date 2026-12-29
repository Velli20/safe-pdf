//! The predefined CJK character collections.

use read_fonts::{FontRef, TableProvider};

use crate::font::{FontFace, FontSource};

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

    /// Whether the font file `source` states that it is made for text of this collection.
    #[must_use]
    pub fn is_declared_by(self, source: &FontSource) -> bool {
        let FontSource::Memory {
            data, face_index, ..
        } = source
        else {
            return false;
        };
        // The bits of the code pages in the `OS/2` table. Korean has two.
        let code_pages: u32 = match self {
            Self::Japan1 => 1 << 17,
            Self::Gb1 => 1 << 18,
            Self::Cns1 => 1 << 20,
            Self::Korea1 => 1 << 19 | 1 << 21,
        };
        FontRef::from_index(data, *face_index)
            .and_then(|font| font.os2())
            .ok()
            .and_then(|table| table.ul_code_page_range_1())
            .is_some_and(|declared| declared & code_pages != 0)
    }

    /// Whether `face` has common characters of this collection. Fonts for another one can have
    /// them too.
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
