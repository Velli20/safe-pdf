//! The font of text that is found, selected and copied, but not seen.

use std::{collections::HashMap, sync::Arc};

use pdf_cmap::UnicodeSequence;
use pdf_font::{GlyphId, flags::FontFlags};
use pdf_font_subset::{BlankFont, SubsetFormat};
use pdf_graphics::rect::Rect;
use pdf_object_reader::object_variant::ObjectVariant;
use pdf_object_writer::{
    DictionaryEncoder, ObjectRef, ObjectStore, ObjectWriteResult, ToPdfObject,
};

use crate::{
    embedded_font::{CidFont, UsedCode},
    error::{FontEmbeddingError, FontEmbeddingResult},
    font_file::FontFile,
    to_unicode_writer::ToUnicodeWriter,
};

/// The PostScript name of the font.
const NAME: &str = "Glyphless";

/// The size of the program's em square, which makes its units those of PDF widths.
const UNITS_PER_EM: u16 = 1000;

/// How far lines reach above the baseline.
const ASCENT: i16 = 800;

/// How far lines reach below the baseline.
const DESCENT: i16 = -200;

/// The advances of the missing glyph and of the glyphs for narrow characters, wide ones and spaces.
const ADVANCES: [u16; 4] = [500, 500, 1000, 250];

/// The blocks whose characters take a full em, as in East Asian fonts.
const WIDE_BLOCKS: [std::ops::RangeInclusive<char>; 9] = [
    '\u{1100}'..='\u{115F}',
    '\u{2E80}'..='\u{A4CF}',
    '\u{AC00}'..='\u{D7A3}',
    '\u{F900}'..='\u{FAFF}',
    '\u{FE30}'..='\u{FE6F}',
    '\u{FF00}'..='\u{FF60}',
    '\u{FFE0}'..='\u{FFE6}',
    '\u{1F300}'..='\u{1FAFF}',
    '\u{20000}'..='\u{3FFFD}',
];

/// The glyphs of the program that characters are shown with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlankGlyph {
    /// Half an em wide.
    Narrow,
    /// An em wide.
    Wide,
    /// A quarter of an em wide.
    Space,
}

impl BlankGlyph {
    /// The glyph for text that starts with `character`.
    fn of(character: char) -> Self {
        if character == ' ' {
            return Self::Space;
        }
        let mut blocks = WIDE_BLOCKS.iter();
        if blocks.any(|block| block.contains(&character)) {
            Self::Wide
        } else {
            Self::Narrow
        }
    }

    /// The index in the program.
    fn index(self) -> u16 {
        match self {
            Self::Narrow => 1,
            Self::Wide => 2,
            Self::Space => 3,
        }
    }

    /// The advance in thousandths of an em.
    fn advance(self) -> f32 {
        match self {
            Self::Narrow => 500.0,
            Self::Wide => 1000.0,
            Self::Space => 250.0,
        }
    }
}

/// A code of the font with the text it stands for.
#[derive(Debug, Clone, PartialEq)]
struct GlyphlessCode {
    /// The text.
    text: UnicodeSequence,
    /// The glyph.
    glyph: BlankGlyph,
}

/// Text to show as one code of a [`GlyphlessFont`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlyphlessGlyph {
    /// The code, which takes two bytes in content streams.
    pub code: u16,
    /// The advance in ems.
    pub advance: f32,
}

/// A small font without outlines, whose codes stand for any text.
///
/// Each piece of text shown with it, such as a character with its accents, gets a code of its
/// own. That makes the font independent of the scripts that fonts of the host support.
#[derive(Debug, Clone)]
pub struct GlyphlessFont {
    /// The object the font will be written as.
    reference: ObjectRef<Self>,
    /// The codes in use from code 1 on.
    codes: Vec<GlyphlessCode>,
    /// The code of each text.
    known: HashMap<Arc<str>, u16>,
}

impl GlyphlessFont {
    /// How far lines reach above the baseline, in ems.
    pub const ASCENT: f32 = 0.8;

    /// How far lines reach below the baseline, in ems.
    pub const DESCENT: f32 = 0.2;

    /// Creates the font that will be written as `reference`.
    pub(crate) fn new(reference: ObjectRef<Self>) -> Self {
        Self {
            reference,
            codes: Vec::new(),
            known: HashMap::new(),
        }
    }

    /// The object the font will be written as.
    #[must_use]
    pub fn reference(&self) -> ObjectRef<Self> {
        self.reference
    }

    /// The code for `text`, which is selected and copied as a unit.
    ///
    /// # Errors
    /// Fails when all codes are taken.
    pub fn encode(&mut self, text: &str) -> FontEmbeddingResult<GlyphlessGlyph> {
        let glyph = text
            .chars()
            .next()
            .map_or(BlankGlyph::Narrow, BlankGlyph::of);
        let advance = glyph.advance() / f32::from(UNITS_PER_EM);
        if let Some(&code) = self.known.get(text) {
            return Ok(GlyphlessGlyph { code, advance });
        }
        let last = u16::try_from(self.codes.len()).ok();
        let code = last.and_then(|last| last.checked_add(1));
        let code = code.ok_or(FontEmbeddingError::TooManyCodes)?;
        self.codes.push(GlyphlessCode {
            text: text.chars().collect(),
            glyph,
        });
        self.known.insert(text.into(), code);
        Ok(GlyphlessGlyph { code, advance })
    }

    /// Whether this is written as the same object as `other`, and its codes mean the same.
    pub(crate) fn covers(&self, other: &Self) -> bool {
        self.reference == other.reference && self.codes.starts_with(&other.codes)
    }

    /// The codes in use with their widths.
    fn used_codes(&self) -> Vec<UsedCode<'_>> {
        let codes = (1..=u16::MAX).zip(&self.codes);
        codes
            .map(|(code, used)| UsedCode {
                glyph: GlyphId(u32::from(used.glyph.index())),
                code,
                width: used.glyph.advance(),
                text: &used.text,
            })
            .collect()
    }

    /// The indices of the glyphs that the codes show, two bytes for each from code 0 on.
    fn glyph_map(&self) -> Vec<u8> {
        let glyphs = self.codes.iter().map(|used| used.glyph.index());
        let glyphs = std::iter::once(0).chain(glyphs);
        glyphs.flat_map(u16::to_be_bytes).collect()
    }
}

impl ToPdfObject for GlyphlessFont {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let program = BlankFont {
            name: NAME,
            units_per_em: UNITS_PER_EM,
            ascent: ASCENT,
            descent: DESCENT,
            advances: &ADVANCES,
        };
        let program = program.build().map_err(FontEmbeddingError::from)?;
        let codes = self.used_codes();
        let file = objects.add(&FontFile(&program))?;
        let descriptor = objects.add(&GlyphlessDescriptor { file })?;
        let glyph_map = objects.add_stream(self.glyph_map())?;
        let descendant = objects.add(&CidFont {
            name: NAME,
            format: SubsetFormat::TrueType,
            descriptor,
            glyph_map: Some(glyph_map),
            codes: &codes,
        })?;
        let to_unicode = ToUnicodeWriter::new(&codes).write()?;
        let to_unicode = objects.add_stream(to_unicode)?;

        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"Font");
        dictionary.name(b"Subtype", b"Type0");
        dictionary.name(b"BaseFont", NAME.as_bytes());
        dictionary.name(b"Encoding", b"Identity-H");
        dictionary.entry(b"DescendantFonts", [descendant].as_slice())?;
        dictionary.entry(b"ToUnicode", &to_unicode)?;
        Ok(dictionary.finish())
    }
}

/// The metrics of the glyphless font.
struct GlyphlessDescriptor<'a> {
    /// The embedded program.
    file: ObjectRef<FontFile<'a>>,
}

impl ToPdfObject for GlyphlessDescriptor<'_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let ascent = f32::from(ASCENT);
        let descent = f32::from(DESCENT);
        let bounds = Rect {
            left: 0.0,
            top: descent,
            right: f32::from(UNITS_PER_EM),
            bottom: ascent,
        };
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"FontDescriptor");
        dictionary.name(b"FontName", NAME.as_bytes());
        dictionary.entry(b"Flags", &i64::from(FontFlags::SYMBOLIC.bits()))?;
        dictionary.entry(b"FontBBox", &bounds)?;
        dictionary.entry(b"ItalicAngle", &0.0_f32)?;
        dictionary.entry(b"Ascent", &ascent)?;
        dictionary.entry(b"Descent", &descent)?;
        dictionary.entry(b"CapHeight", &ascent)?;
        dictionary.entry(b"StemV", &80.0_f32)?;
        dictionary.entry(b"FontFile2", &self.file)?;
        Ok(dictionary.finish())
    }
}
