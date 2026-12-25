//! Reduction of font programs to the glyphs a document uses.

use std::collections::BTreeMap;

use pdf_font::GlyphId;
use pdf_object_reader::object_variant::ObjectVariant;
use write_fonts::FontBuilder;

use crate::{
    dictionary_encoder::DictionaryEncoder,
    error::WriteResult,
    font_program::{FontOutlines, FontProgram},
    font_subset_cff::CffSubsetter,
    font_subset_error::FontSubsetError,
    font_subset_glyf::GlyfSubsetter,
    object_store::ObjectStore,
    to_pdf_object::ToPdfObject,
};

/// How an embedded program is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubsetFormat {
    /// An OpenType file with TrueType outlines.
    TrueType,
    /// A bare CFF program.
    Cff,
}

/// A font program holding only some of its glyphs.
///
/// Its glyphs keep their codes, so those already written into content streams stay valid.
#[derive(Debug, Clone)]
pub struct FontSubset {
    /// The program bytes.
    pub data: Vec<u8>,
    /// The program format, which decides how it is embedded.
    pub format: SubsetFormat,
    /// The six-letter tag that prefixes the font's name; `None` when no glyphs were left out.
    pub tag: Option<String>,
}

impl FontSubset {
    /// Reduces `program` to the glyphs in `codes`, the glyphs those are composed of, and
    /// `.notdef`. A program is kept whole when its license forbids subsetting, or when a glyph
    /// refers to others by name.
    ///
    /// # Errors
    /// Fails when the program is malformed.
    pub fn new(
        program: &FontProgram,
        codes: &BTreeMap<GlyphId, u16>,
    ) -> Result<Self, FontSubsetError> {
        let format = match program.parsed().outlines {
            FontOutlines::Glyf => SubsetFormat::TrueType,
            FontOutlines::Cff(_) => SubsetFormat::Cff,
        };
        let subset = match program.allows_subsetting() {
            true => program.reduced(codes)?,
            false => None,
        };
        Ok(match subset {
            Some(data) => Self {
                data,
                format,
                tag: Some(subset_tag(program.name(), codes.keys().copied())),
            },
            None => Self {
                data: program.whole(),
                format,
                tag: None,
            },
        })
    }

    /// The name of the subset of the font `name`.
    pub(crate) fn font_name(&self, name: &str) -> String {
        match &self.tag {
            Some(tag) => format!("{tag}+{name}"),
            None => name.to_owned(),
        }
    }
}

impl ToPdfObject for FontSubset {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        match self.format {
            SubsetFormat::TrueType => {
                dictionary.entry(b"Length1", &i64::try_from(self.data.len())?)?;
            }
            SubsetFormat::Cff => dictionary.name(b"Subtype", b"CIDFontType0C"),
        }
        Ok(dictionary.finish_stream(self.data.clone()))
    }
}

impl FontProgram {
    /// The program with only the glyphs in `codes` and those they are composed of, or `None`
    /// when it has to stay whole.
    fn reduced(&self, codes: &BTreeMap<GlyphId, u16>) -> Result<Option<Vec<u8>>, FontSubsetError> {
        match &self.parsed().outlines {
            FontOutlines::Glyf => GlyfSubsetter::new(&self.parsed().tables)?
                .subset(
                    codes
                        .keys()
                        .map(|glyph| read_fonts::types::GlyphId::new(glyph.0)),
                )
                .map(Some),
            FontOutlines::Cff(font) => CffSubsetter::new(self.name(), font)?.subset(codes),
        }
    }

    /// The program with all its glyphs. A face of a collection becomes a file of its own.
    fn whole(&self) -> Vec<u8> {
        match &self.parsed().outlines {
            FontOutlines::Glyf => FontBuilder::new()
                .copy_missing_tables(self.parsed().tables.clone())
                .build(),
            FontOutlines::Cff(font) => font.data().to_vec(),
        }
    }
}

/// Six letters that differ between subsets of the font `name` with different glyphs.
fn subset_tag(name: &str, glyphs: impl Iterator<Item = GlyphId>) -> String {
    /// The start value and multiplier of the 64-bit FNV-1a hash.
    const OFFSET_BASIS: u64 = 0xCBF2_9CE4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01B3;
    let glyphs = glyphs.flat_map(|glyph| glyph.0.to_be_bytes());
    let mut hash = name.bytes().chain(glyphs).fold(OFFSET_BASIS, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(PRIME)
    });
    let mut tag = String::with_capacity(6);
    for _ in 0..6 {
        tag.extend(('A'..='Z').nth(usize::try_from(hash % 26).unwrap_or_default()));
        hash /= 26;
    }
    tag
}
