//! The glyph order of the Calibri font family.
//!
//! Calibri follows neither the standard Macintosh glyph order nor the order the TrueType core
//! fonts share. A PDF that names Calibri without embedding it, and selects glyphs by index
//! through an Identity CIDFontType2, relies on Calibri's own order.

/// One glyph index and the character its glyph draws.
pub(crate) struct IndexedCharacter {
    /// Glyph index in the font.
    pub(crate) index: u16,
    /// Character the glyph at `index` draws.
    pub(crate) character: char,
}

/// Known Calibri glyph indices and their characters, sorted by index. Indices 1 and 3 are
/// blank glyphs and map to a space.
pub(crate) const CALIBRI_GLYPHS: [IndexedCharacter; 118] = [
    IndexedCharacter {
        index: 1,
        character: '\u{0020}',
    },
    IndexedCharacter {
        index: 3,
        character: '\u{0020}',
    },
    IndexedCharacter {
        index: 4,
        character: '\u{0041}',
    },
    IndexedCharacter {
        index: 5,
        character: '\u{00C0}',
    },
    IndexedCharacter {
        index: 6,
        character: '\u{00C1}',
    },
    IndexedCharacter {
        index: 9,
        character: '\u{00C4}',
    },
    IndexedCharacter {
        index: 17,
        character: '\u{0042}',
    },
    IndexedCharacter {
        index: 18,
        character: '\u{0043}',
    },
    IndexedCharacter {
        index: 21,
        character: '\u{010C}',
    },
    IndexedCharacter {
        index: 24,
        character: '\u{0044}',
    },
    IndexedCharacter {
        index: 28,
        character: '\u{0045}',
    },
    IndexedCharacter {
        index: 29,
        character: '\u{00C8}',
    },
    IndexedCharacter {
        index: 30,
        character: '\u{00C9}',
    },
    IndexedCharacter {
        index: 32,
        character: '\u{011A}',
    },
    IndexedCharacter {
        index: 38,
        character: '\u{0046}',
    },
    IndexedCharacter {
        index: 39,
        character: '\u{0047}',
    },
    IndexedCharacter {
        index: 44,
        character: '\u{0048}',
    },
    IndexedCharacter {
        index: 47,
        character: '\u{0049}',
    },
    IndexedCharacter {
        index: 48,
        character: '\u{00CC}',
    },
    IndexedCharacter {
        index: 49,
        character: '\u{00CD}',
    },
    IndexedCharacter {
        index: 58,
        character: '\u{004A}',
    },
    IndexedCharacter {
        index: 60,
        character: '\u{004B}',
    },
    IndexedCharacter {
        index: 62,
        character: '\u{004C}',
    },
    IndexedCharacter {
        index: 68,
        character: '\u{004D}',
    },
    IndexedCharacter {
        index: 69,
        character: '\u{004E}',
    },
    IndexedCharacter {
        index: 75,
        character: '\u{004F}',
    },
    IndexedCharacter {
        index: 76,
        character: '\u{00D2}',
    },
    IndexedCharacter {
        index: 80,
        character: '\u{00D6}',
    },
    IndexedCharacter {
        index: 87,
        character: '\u{0050}',
    },
    IndexedCharacter {
        index: 89,
        character: '\u{0051}',
    },
    IndexedCharacter {
        index: 90,
        character: '\u{0052}',
    },
    IndexedCharacter {
        index: 92,
        character: '\u{0158}',
    },
    IndexedCharacter {
        index: 94,
        character: '\u{0053}',
    },
    IndexedCharacter {
        index: 97,
        character: '\u{0160}',
    },
    IndexedCharacter {
        index: 100,
        character: '\u{0054}',
    },
    IndexedCharacter {
        index: 104,
        character: '\u{0055}',
    },
    IndexedCharacter {
        index: 109,
        character: '\u{00DC}',
    },
    IndexedCharacter {
        index: 115,
        character: '\u{0056}',
    },
    IndexedCharacter {
        index: 116,
        character: '\u{0057}',
    },
    IndexedCharacter {
        index: 121,
        character: '\u{0058}',
    },
    IndexedCharacter {
        index: 122,
        character: '\u{0059}',
    },
    IndexedCharacter {
        index: 124,
        character: '\u{00DD}',
    },
    IndexedCharacter {
        index: 127,
        character: '\u{005A}',
    },
    IndexedCharacter {
        index: 129,
        character: '\u{017D}',
    },
    IndexedCharacter {
        index: 258,
        character: '\u{0061}',
    },
    IndexedCharacter {
        index: 259,
        character: '\u{00E0}',
    },
    IndexedCharacter {
        index: 260,
        character: '\u{00E1}',
    },
    IndexedCharacter {
        index: 263,
        character: '\u{00E4}',
    },
    IndexedCharacter {
        index: 268,
        character: '\u{0105}',
    },
    IndexedCharacter {
        index: 271,
        character: '\u{0062}',
    },
    IndexedCharacter {
        index: 272,
        character: '\u{0063}',
    },
    IndexedCharacter {
        index: 273,
        character: '\u{0107}',
    },
    IndexedCharacter {
        index: 275,
        character: '\u{010D}',
    },
    IndexedCharacter {
        index: 282,
        character: '\u{0064}',
    },
    IndexedCharacter {
        index: 286,
        character: '\u{0065}',
    },
    IndexedCharacter {
        index: 287,
        character: '\u{00E8}',
    },
    IndexedCharacter {
        index: 288,
        character: '\u{00E9}',
    },
    IndexedCharacter {
        index: 290,
        character: '\u{011B}',
    },
    IndexedCharacter {
        index: 295,
        character: '\u{0119}',
    },
    IndexedCharacter {
        index: 296,
        character: '\u{0066}',
    },
    IndexedCharacter {
        index: 336,
        character: '\u{0067}',
    },
    IndexedCharacter {
        index: 346,
        character: '\u{0068}',
    },
    IndexedCharacter {
        index: 349,
        character: '\u{0069}',
    },
    IndexedCharacter {
        index: 350,
        character: '\u{00EC}',
    },
    IndexedCharacter {
        index: 351,
        character: '\u{00ED}',
    },
    IndexedCharacter {
        index: 361,
        character: '\u{006A}',
    },
    IndexedCharacter {
        index: 364,
        character: '\u{006B}',
    },
    IndexedCharacter {
        index: 367,
        character: '\u{006C}',
    },
    IndexedCharacter {
        index: 371,
        character: '\u{0142}',
    },
    IndexedCharacter {
        index: 373,
        character: '\u{006D}',
    },
    IndexedCharacter {
        index: 374,
        character: '\u{006E}',
    },
    IndexedCharacter {
        index: 381,
        character: '\u{006F}',
    },
    IndexedCharacter {
        index: 382,
        character: '\u{00F2}',
    },
    IndexedCharacter {
        index: 383,
        character: '\u{00F3}',
    },
    IndexedCharacter {
        index: 386,
        character: '\u{00F6}',
    },
    IndexedCharacter {
        index: 393,
        character: '\u{0070}',
    },
    IndexedCharacter {
        index: 395,
        character: '\u{0071}',
    },
    IndexedCharacter {
        index: 396,
        character: '\u{0072}',
    },
    IndexedCharacter {
        index: 398,
        character: '\u{0159}',
    },
    IndexedCharacter {
        index: 400,
        character: '\u{0073}',
    },
    IndexedCharacter {
        index: 401,
        character: '\u{015B}',
    },
    IndexedCharacter {
        index: 403,
        character: '\u{0161}',
    },
    IndexedCharacter {
        index: 410,
        character: '\u{0074}',
    },
    IndexedCharacter {
        index: 437,
        character: '\u{0075}',
    },
    IndexedCharacter {
        index: 442,
        character: '\u{00FC}',
    },
    IndexedCharacter {
        index: 448,
        character: '\u{0076}',
    },
    IndexedCharacter {
        index: 449,
        character: '\u{0077}',
    },
    IndexedCharacter {
        index: 454,
        character: '\u{0078}',
    },
    IndexedCharacter {
        index: 455,
        character: '\u{0079}',
    },
    IndexedCharacter {
        index: 457,
        character: '\u{00FD}',
    },
    IndexedCharacter {
        index: 460,
        character: '\u{007A}',
    },
    IndexedCharacter {
        index: 462,
        character: '\u{017E}',
    },
    IndexedCharacter {
        index: 463,
        character: '\u{017C}',
    },
    IndexedCharacter {
        index: 853,
        character: '\u{002C}',
    },
    IndexedCharacter {
        index: 855,
        character: '\u{003A}',
    },
    IndexedCharacter {
        index: 856,
        character: '\u{002E}',
    },
    IndexedCharacter {
        index: 876,
        character: '\u{002F}',
    },
    IndexedCharacter {
        index: 878,
        character: '\u{002D}',
    },
    IndexedCharacter {
        index: 882,
        character: '\u{002D}',
    },
    IndexedCharacter {
        index: 894,
        character: '\u{0028}',
    },
    IndexedCharacter {
        index: 895,
        character: '\u{0029}',
    },
    IndexedCharacter {
        index: 896,
        character: '\u{005B}',
    },
    IndexedCharacter {
        index: 897,
        character: '\u{005D}',
    },
    IndexedCharacter {
        index: 923,
        character: '\u{0040}',
    },
    IndexedCharacter {
        index: 940,
        character: '\u{00A3}',
    },
    IndexedCharacter {
        index: 1004,
        character: '\u{0030}',
    },
    IndexedCharacter {
        index: 1005,
        character: '\u{0031}',
    },
    IndexedCharacter {
        index: 1006,
        character: '\u{0032}',
    },
    IndexedCharacter {
        index: 1007,
        character: '\u{0033}',
    },
    IndexedCharacter {
        index: 1008,
        character: '\u{0034}',
    },
    IndexedCharacter {
        index: 1009,
        character: '\u{0035}',
    },
    IndexedCharacter {
        index: 1010,
        character: '\u{0036}',
    },
    IndexedCharacter {
        index: 1011,
        character: '\u{0037}',
    },
    IndexedCharacter {
        index: 1012,
        character: '\u{0038}',
    },
    IndexedCharacter {
        index: 1013,
        character: '\u{0039}',
    },
    IndexedCharacter {
        index: 1081,
        character: '\u{0025}',
    },
    IndexedCharacter {
        index: 1085,
        character: '\u{002B}',
    },
    IndexedCharacter {
        index: 1086,
        character: '\u{002D}',
    },
];
