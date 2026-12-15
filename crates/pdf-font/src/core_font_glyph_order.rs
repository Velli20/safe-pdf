//! The glyph order the TrueType core fonts share beyond the standard Macintosh glyph order.
//!
//! Arial, Times New Roman, Courier New and Tahoma keep the standard Macintosh order for their
//! first 258 glyphs. A PDF that names one of these fonts without embedding it, and selects glyphs
//! by index, relies on that order. After it, all four continue with the same Latin Extended,
//! Greek and Hebrew glyphs, except from index 312 to 652: there Arial, Times New Roman and Courier
//! New share arrows, box drawing, more Latin Extended, Greek and Cyrillic, and Tahoma has an order
//! of its own. Arial Black keeps only the first 258 glyphs of the shared order; of its own order
//! after them, only a few indices are known. Century Gothic also starts with those 258 glyphs, and
//! its order after them is not known. Verdana follows the shared order below index 312, and from
//! there the order of Arial, Times New Roman and Courier New without its arrows and box drawing.

use read_fonts::{ps::agl, tables::post::DEFAULT_GLYPH_NAMES};

/// Glyph order of a non-embedded core font whose glyphs a PDF selects by index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CoreFontGlyphOrder {
    /// The order Arial, Times New Roman and Courier New share.
    Standard,
    /// Tahoma's order, which follows the shared order only outside indices 312 to 652.
    Tahoma,
    /// Arial Black's order, which follows the shared order only below index 258.
    ArialBlack,
    /// The standard Macintosh order alone, for a font whose glyphs from index 258 on are not known.
    Macintosh,
    /// Verdana's order, which follows the shared order below index 312 and the order Arial, Times
    /// New Roman and Courier New share from there to index 570, without its arrows and box drawing.
    Verdana,
}

impl CoreFontGlyphOrder {
    /// Returns the character of the glyph at `index` in this order, if known.
    pub(crate) fn unicode(self, index: usize) -> Option<char> {
        if let Some(name) = DEFAULT_GLYPH_NAMES.get(index) {
            return agl::name_to_char(name);
        }
        match self {
            Self::Standard => SHARED_GLYPH_RUNS
                .iter()
                .chain(&EXTENDED_GLYPH_RUNS)
                .find_map(|run| run.character(index)),
            Self::Tahoma => SHARED_GLYPH_RUNS
                .iter()
                .find_map(|run| run.character(index)),
            Self::ArialBlack => ARIAL_BLACK_GLYPH_RUNS
                .iter()
                .find_map(|run| run.character(index)),
            Self::Macintosh => None,
            Self::Verdana if index < VERDANA_EXTENDED_START => SHARED_GLYPH_RUNS
                .iter()
                .find_map(|run| run.character(index)),
            Self::Verdana => {
                let index = index.checked_add(VERDANA_OMITTED_GLYPHS)?;
                EXTENDED_GLYPH_RUNS
                    .iter()
                    .find_map(|run| run.character(index))
            }
        }
    }
}

/// Consecutive glyph indices and the characters of their glyphs in index order.
struct GlyphRun {
    /// Glyph index of the first character.
    first: u16,
    /// Characters of the run's glyphs in index order.
    characters: &'static [char],
}

impl GlyphRun {
    /// Returns the character of the glyph at `index`, if the run covers it.
    fn character(&self, index: usize) -> Option<char> {
        self.characters
            .get(index.checked_sub(usize::from(self.first))?)
            .copied()
    }
}

/// Runs all four core fonts share from index 258 on.
const SHARED_GLYPH_RUNS: [GlyphRun; 3] = [
    GlyphRun {
        first: 258,
        characters: &[
            '\u{0102}', '\u{0103}', '\u{0104}', '\u{0105}', '\u{010E}', '\u{010F}', '\u{0110}',
            '\u{0118}', '\u{0119}', '\u{011A}', '\u{011B}', '\u{0139}', '\u{013A}', '\u{013D}',
            '\u{013E}', '\u{013F}', '\u{0140}', '\u{0143}', '\u{0144}', '\u{0147}', '\u{0148}',
            '\u{0150}', '\u{0151}', '\u{0154}', '\u{0155}', '\u{0158}', '\u{0159}', '\u{015A}',
            '\u{015B}', '\u{0162}', '\u{0163}', '\u{0164}', '\u{0165}', '\u{016E}', '\u{016F}',
            '\u{0170}', '\u{0171}', '\u{0179}', '\u{017A}', '\u{017B}', '\u{017C}', '\u{0393}',
            '\u{0398}', '\u{03A6}', '\u{03B1}', '\u{03B4}', '\u{03B5}', '\u{03C3}', '\u{03C4}',
            '\u{03C6}', '\u{2017}', '\u{203C}', '\u{207F}', '\u{20A7}',
        ],
    },
    GlyphRun {
        first: 653,
        characters: &[
            '\u{05B0}', '\u{05B1}', '\u{05B2}', '\u{05B3}', '\u{05B4}', '\u{05B5}', '\u{05B6}',
            '\u{05B7}', '\u{05B8}', '\u{05B9}', '\u{05BB}', '\u{05BC}', '\u{05BD}', '\u{05BE}',
            '\u{05BF}', '\u{05C0}', '\u{05C1}', '\u{05C2}', '\u{05C3}', '\u{05D0}', '\u{05D1}',
            '\u{05D2}', '\u{05D3}', '\u{05D4}', '\u{05D5}', '\u{05D6}', '\u{05D7}', '\u{05D8}',
            '\u{05D9}', '\u{05DA}', '\u{05DB}', '\u{05DC}', '\u{05DD}', '\u{05DE}', '\u{05DF}',
            '\u{05E0}', '\u{05E1}', '\u{05E2}', '\u{05E3}', '\u{05E4}', '\u{05E5}', '\u{05E6}',
            '\u{05E7}', '\u{05E8}', '\u{05E9}', '\u{05EA}', '\u{05F0}', '\u{05F1}', '\u{05F2}',
            '\u{05F3}', '\u{05F4}', '\u{20AA}',
        ],
    },
    GlyphRun {
        first: 710,
        characters: &[
            '\u{FB20}', '\u{FB2A}', '\u{FB2B}', '\u{FB2C}', '\u{FB2D}', '\u{FB2E}', '\u{FB2F}',
            '\u{FB30}', '\u{FB31}', '\u{FB32}', '\u{FB33}', '\u{FB34}', '\u{FB35}', '\u{FB36}',
            '\u{FB38}', '\u{FB39}', '\u{FB3A}', '\u{FB3B}', '\u{FB3C}', '\u{FB3E}', '\u{FB40}',
            '\u{FB41}', '\u{FB43}', '\u{FB44}', '\u{FB46}', '\u{FB47}', '\u{FB48}', '\u{FB49}',
            '\u{FB4A}', '\u{FB4B}', '\u{FB4C}', '\u{FB4D}', '\u{FB4E}', '\u{FB4F}', '\u{200C}',
            '\u{200D}', '\u{200E}', '\u{200F}',
        ],
    },
];

/// The known glyphs of Arial Black's own order from index 258 on.
const ARIAL_BLACK_GLYPH_RUNS: [GlyphRun; 2] = [
    GlyphRun {
        first: 264,
        characters: &['\u{0105}'],
    },
    GlyphRun {
        first: 291,
        characters: &['\u{015A}'],
    },
];

/// Index from which Verdana follows [`EXTENDED_GLYPH_RUNS`] instead of [`SHARED_GLYPH_RUNS`].
const VERDANA_EXTENDED_START: usize = 312;

/// Number of arrow and box drawing glyphs that start [`EXTENDED_GLYPH_RUNS`] and Verdana lacks.
const VERDANA_OMITTED_GLYPHS: usize = 82;

/// Runs from index 312 to 652 that Arial, Times New Roman and Courier New share and Tahoma lacks.
const EXTENDED_GLYPH_RUNS: [GlyphRun; 2] = [
    GlyphRun {
        first: 312,
        characters: &[
            '\u{2190}', '\u{2191}', '\u{2192}', '\u{2193}', '\u{2194}', '\u{2195}', '\u{21A8}',
            '\u{221F}', '\u{2229}', '\u{2261}', '\u{2302}', '\u{2310}', '\u{2320}', '\u{2321}',
            '\u{2500}', '\u{2502}', '\u{250C}', '\u{2510}', '\u{2514}', '\u{2518}', '\u{251C}',
            '\u{2524}', '\u{252C}', '\u{2534}', '\u{253C}', '\u{2550}', '\u{2551}', '\u{2552}',
            '\u{2553}', '\u{2554}', '\u{2555}', '\u{2556}', '\u{2557}', '\u{2558}', '\u{2559}',
            '\u{255A}', '\u{255B}', '\u{255C}', '\u{255D}', '\u{255E}', '\u{255F}', '\u{2560}',
            '\u{2561}', '\u{2562}', '\u{2563}', '\u{2564}', '\u{2565}', '\u{2566}', '\u{2567}',
            '\u{2568}', '\u{2569}', '\u{256A}', '\u{256B}', '\u{256C}', '\u{2580}', '\u{2584}',
            '\u{2588}', '\u{258C}', '\u{2590}', '\u{2591}', '\u{2592}', '\u{2593}', '\u{25A0}',
            '\u{25AC}', '\u{25B2}', '\u{25BA}', '\u{25BC}', '\u{25C4}', '\u{25CB}', '\u{25D8}',
            '\u{25D9}', '\u{263A}', '\u{263B}', '\u{263C}', '\u{2640}', '\u{2642}', '\u{2660}',
            '\u{2663}', '\u{2665}', '\u{2666}', '\u{266A}', '\u{266B}', '\u{0132}', '\u{0133}',
            '\u{0149}', '\u{2032}', '\u{2033}', '\u{2105}', '\u{2113}', '\u{25A1}', '\u{25AA}',
            '\u{25AB}', '\u{25CF}', '\u{25E6}', '\u{0100}', '\u{0101}', '\u{0108}', '\u{0109}',
            '\u{010A}', '\u{010B}', '\u{0112}', '\u{0113}', '\u{0114}', '\u{0115}', '\u{0116}',
            '\u{0117}', '\u{011C}', '\u{011D}', '\u{0120}', '\u{0121}', '\u{0122}', '\u{0123}',
            '\u{0124}', '\u{0125}', '\u{0126}', '\u{0127}', '\u{0128}', '\u{0129}', '\u{012A}',
            '\u{012B}', '\u{012C}', '\u{012D}', '\u{012E}', '\u{012F}', '\u{0134}', '\u{0135}',
            '\u{0136}', '\u{0137}', '\u{0138}', '\u{013B}', '\u{013C}', '\u{0145}', '\u{0146}',
            '\u{014A}', '\u{014B}', '\u{014C}', '\u{014D}', '\u{014E}', '\u{014F}', '\u{0156}',
            '\u{0157}', '\u{015C}', '\u{015D}', '\u{0166}', '\u{0167}', '\u{0168}', '\u{0169}',
            '\u{016A}', '\u{016B}', '\u{016C}', '\u{016D}', '\u{0172}', '\u{0173}', '\u{0174}',
            '\u{0175}', '\u{0176}', '\u{0177}', '\u{017F}', '\u{01FA}', '\u{01FB}', '\u{01FC}',
            '\u{01FD}', '\u{01FE}', '\u{01FF}', '\u{0387}', '\u{1E80}', '\u{1E81}', '\u{1E82}',
            '\u{1E83}', '\u{1E84}', '\u{1E85}', '\u{1EF2}', '\u{1EF3}', '\u{201B}', '\u{203E}',
            '\u{20A4}', '\u{212E}', '\u{215B}', '\u{215C}', '\u{215D}', '\u{215E}',
        ],
    },
    GlyphRun {
        first: 495,
        characters: &[
            '\u{0384}', '\u{0385}', '\u{0386}', '\u{0388}', '\u{0389}', '\u{038A}', '\u{038C}',
            '\u{038E}', '\u{038F}', '\u{0390}', '\u{0391}', '\u{0392}', '\u{0394}', '\u{0395}',
            '\u{0396}', '\u{0397}', '\u{0399}', '\u{039A}', '\u{039B}', '\u{039C}', '\u{039D}',
            '\u{039E}', '\u{039F}', '\u{03A0}', '\u{03A1}', '\u{03A3}', '\u{03A4}', '\u{03A5}',
            '\u{03A7}', '\u{03A8}', '\u{03A9}', '\u{03AA}', '\u{03AB}', '\u{03AC}', '\u{03AD}',
            '\u{03AE}', '\u{03AF}', '\u{03B0}', '\u{03B2}', '\u{03B3}', '\u{03B6}', '\u{03B7}',
            '\u{03B8}', '\u{03B9}', '\u{03BA}', '\u{03BB}', '\u{03BC}', '\u{03BD}', '\u{03BE}',
            '\u{03BF}', '\u{03C1}', '\u{03C2}', '\u{03C5}', '\u{03C7}', '\u{03C8}', '\u{03C9}',
            '\u{03CA}', '\u{03CB}', '\u{03CC}', '\u{03CD}', '\u{03CE}', '\u{0401}', '\u{0402}',
            '\u{0403}', '\u{0404}', '\u{0405}', '\u{0406}', '\u{0407}', '\u{0408}', '\u{0409}',
            '\u{040A}', '\u{040B}', '\u{040C}', '\u{040E}', '\u{040F}', '\u{0410}', '\u{0411}',
            '\u{0412}', '\u{0413}', '\u{0414}', '\u{0415}', '\u{0416}', '\u{0417}', '\u{0418}',
            '\u{0419}', '\u{041A}', '\u{041B}', '\u{041C}', '\u{041D}', '\u{041E}', '\u{041F}',
            '\u{0420}', '\u{0421}', '\u{0422}', '\u{0423}', '\u{0424}', '\u{0425}', '\u{0426}',
            '\u{0427}', '\u{0428}', '\u{0429}', '\u{042A}', '\u{042B}', '\u{042C}', '\u{042D}',
            '\u{042E}', '\u{042F}', '\u{0430}', '\u{0431}', '\u{0432}', '\u{0433}', '\u{0434}',
            '\u{0435}', '\u{0436}', '\u{0437}', '\u{0438}', '\u{0439}', '\u{043A}', '\u{043B}',
            '\u{043C}', '\u{043D}', '\u{043E}', '\u{043F}', '\u{0440}', '\u{0441}', '\u{0442}',
            '\u{0443}', '\u{0444}', '\u{0445}', '\u{0446}', '\u{0447}', '\u{0448}', '\u{0449}',
            '\u{044A}', '\u{044B}', '\u{044C}', '\u{044D}', '\u{044E}', '\u{044F}', '\u{0451}',
            '\u{0452}', '\u{0453}', '\u{0454}', '\u{0455}', '\u{0456}', '\u{0457}', '\u{0458}',
            '\u{0459}', '\u{045A}', '\u{045B}', '\u{045C}', '\u{045E}', '\u{045F}', '\u{0490}',
            '\u{0491}', '\u{2015}', '\u{2116}', '\u{03C0}',
        ],
    },
];
