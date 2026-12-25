//! Font programs to subset.

use std::collections::BTreeMap;

use read_fonts::{FontRef, ps::cff::CffFontRef, types::GlyphId};
use write_fonts::FontBuilder;

use crate::{
    cff_subsetter::CffSubsetter,
    error::FontSubsetError,
    font_subset::{FontSubset, SubsetFormat},
    glyf_subsetter::GlyfSubsetter,
};

/// The outlines of a font program.
pub enum FontOutlines<'a> {
    /// TrueType outlines.
    Glyf,
    /// Compact Font Format outlines.
    Cff(CffFontRef<'a>),
}

/// A parsed font program to embed, whole or in part.
#[derive(Clone, Copy)]
pub struct SubsetSource<'a> {
    /// The tables.
    pub tables: &'a FontRef<'a>,
    /// The outlines.
    pub outlines: &'a FontOutlines<'a>,
    /// The PostScript name.
    pub name: &'a str,
}

impl SubsetSource<'_> {
    /// Reduces the program to the glyphs in `codes`, the glyphs those are composed of, and
    /// `.notdef`. It is kept whole when a glyph refers to others by name.
    ///
    /// The codes are glyph indices, or CIDs in a program keyed by CID.
    ///
    /// # Errors
    /// Fails when the program is malformed.
    pub fn subset(&self, codes: &BTreeMap<GlyphId, u16>) -> Result<FontSubset, FontSubsetError> {
        let data = match self.outlines {
            FontOutlines::Glyf => {
                Some(GlyfSubsetter::new(self.tables)?.subset(codes.keys().copied())?)
            }
            FontOutlines::Cff(font) => CffSubsetter::new(self.name, font)?.subset(codes)?,
        };
        let Some(data) = data else {
            return Ok(self.whole());
        };
        let tag = subset_tag(self.name, codes.keys().copied());
        Ok(FontSubset {
            data,
            format: self.format(),
            name: format!("{tag}+{}", self.name),
        })
    }

    /// The program with all its glyphs. A face of a collection becomes a file of its own.
    #[must_use]
    pub fn whole(&self) -> FontSubset {
        let data = match self.outlines {
            FontOutlines::Glyf => FontBuilder::new()
                .copy_missing_tables(self.tables.clone())
                .build(),
            FontOutlines::Cff(font) => font.data().to_vec(),
        };
        FontSubset {
            data,
            format: self.format(),
            name: self.name.to_owned(),
        }
    }

    /// The format the program is embedded in.
    fn format(&self) -> SubsetFormat {
        match self.outlines {
            FontOutlines::Glyf => SubsetFormat::TrueType,
            FontOutlines::Cff(_) => SubsetFormat::Cff,
        }
    }
}

/// Six letters that differ between subsets of the font `name` with different glyphs.
fn subset_tag(name: &str, glyphs: impl Iterator<Item = GlyphId>) -> String {
    /// The start value and multiplier of the 64-bit FNV-1a hash.
    const OFFSET_BASIS: u64 = 0xCBF2_9CE4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01B3;
    let glyphs = glyphs.flat_map(|glyph| glyph.to_u32().to_be_bytes());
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
