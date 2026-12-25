//! Reduction of CFF outlines.

use std::collections::BTreeMap;

use read_fonts::{
    FontData, FontRead,
    ps::cff::{CffFontRef, index::Index, v1::Cff},
    types::GlyphId,
};

use crate::{
    cff_dict::{CffDict, CffDictWriter, CffEntry, CffOperator},
    cff_writer::{CffFontDict, CffGlyph, CffPrivate, CffProgram, CffStrings},
    charstring_calls::{CalledSubrs, CharstringCalls},
    error::FontSubsetError,
};

/// The character collection of the new program, whose CIDs mean nothing outside it.
const REGISTRY: &[u8] = b"Adobe";
/// See [`REGISTRY`].
const ORDERING: &[u8] = b"Identity";
/// The CID of `.notdef` in every program.
const NOTDEF_CID: u16 = 0;

/// Rebuilds a CFF program around the glyphs a document uses.
///
/// The result is keyed by CID, with the codes the glyphs already have as their CIDs. The
/// glyphs can then be renumbered, so the ones left out take no space.
pub(crate) struct CffSubsetter<'a> {
    /// The PostScript name.
    name: &'a str,
    /// The CFF program.
    font: &'a CffFontRef<'a>,
    /// Its tables of names and strings.
    tables: Cff<'a>,
    /// Its top dictionary.
    top: CffDict<'a>,
}

/// A font dictionary of the original program that some used glyph belongs to.
struct UsedFontDict<'a> {
    /// Its position in the new program.
    position: u8,
    /// Its entries, except for the private dictionary; none for a program not keyed by CID.
    entries: Vec<CffEntry<'a>>,
    /// The entries of its private dictionary, except for the subroutines.
    private: Vec<CffEntry<'a>>,
    /// Its subroutines.
    subrs: CalledSubrs<'a>,
}

impl<'a> CffSubsetter<'a> {
    /// Reads the dictionaries of `font`, a program with the PostScript name `name`.
    pub(crate) fn new(name: &'a str, font: &'a CffFontRef<'a>) -> Result<Self, FontSubsetError> {
        let tables = Cff::read(FontData::new(font.data()))?;
        Ok(Self {
            name,
            font,
            top: CffDict::parse(tables.top_dicts().get(0)?)?,
            tables,
        })
    }

    /// The program with only the glyphs in `codes`, under those codes, and `.notdef`. `None`
    /// when it has to stay whole because a glyph depends on more than its outline and
    /// subroutines.
    pub(crate) fn subset(
        &self,
        codes: &BTreeMap<GlyphId, u16>,
    ) -> Result<Option<Vec<u8>>, FontSubsetError> {
        let global_subrs = CalledSubrs::new(self.font.global_subrs().clone());
        let mut font_dicts = BTreeMap::new();
        let mut glyphs = BTreeMap::new();
        let used = codes.iter().map(|(glyph, cid)| (*glyph, *cid));
        for (glyph, cid) in used.chain([(GlyphId::NOTDEF, NOTDEF_CID)]) {
            let index = self.font.subfont_index(glyph).unwrap_or_default();
            if !font_dicts.contains_key(&index) {
                let position = u8::try_from(font_dicts.len())?;
                font_dicts.insert(index, self.font_dict(index, position)?);
            }
            let Some(font_dict) = font_dicts.get(&index) else {
                continue;
            };
            let outline = self
                .font
                .charstrings()
                .get(usize::try_from(glyph.to_u32())?)?;
            if !CharstringCalls::new(&global_subrs, &font_dict.subrs).record(outline) {
                return Ok(None);
            }
            glyphs.insert(
                cid,
                CffGlyph {
                    cid,
                    font_dict: font_dict.position,
                    outline,
                },
            );
        }

        let mut strings = CffStrings::default();
        let highest_cid = glyphs.keys().next_back().copied().unwrap_or_default();
        let program = CffProgram {
            name: self.name.as_bytes(),
            top_entries: self.top_entries(highest_cid, &mut strings)?,
            global_subrs: global_subrs.into_called(),
            font_dicts: self.finish_font_dicts(font_dicts, &mut strings)?,
            glyphs: glyphs.into_values().collect(),
            strings,
        };
        program.write().map(Some)
    }

    /// The font dictionary at `index`. A program not keyed by CID has a single private
    /// dictionary, which its top dictionary refers to.
    fn font_dict(&self, index: u16, position: u8) -> Result<UsedFontDict<'a>, FontSubsetError> {
        let from = |offset: i32| self.font.data().get(usize::try_from(offset).ok()?..);
        let (entries, private) = if self.font.is_cid() {
            let array = match self.top.integers(CffOperator::FD_ARRAY).as_deref() {
                Some([offset]) => from(*offset).ok_or(FontSubsetError::MissingDictionary)?,
                _ => return Err(FontSubsetError::MissingDictionary),
            };
            let dict = CffDict::parse(Index::new(array, false)?.get(usize::from(index))?)?;
            let private = dict.integers(CffOperator::PRIVATE);
            (dict.0, private)
        } else {
            (Vec::new(), self.top.integers(CffOperator::PRIVATE))
        };
        let Some([size, offset]) = private.as_deref() else {
            return Err(FontSubsetError::MissingDictionary);
        };
        let private = from(*offset).ok_or(FontSubsetError::MissingDictionary)?;
        let private = private
            .get(..usize::try_from(*size)?)
            .ok_or(FontSubsetError::MissingDictionary)?;

        let subrs_offset = self.font.subfont(index, &[])?.subrs_offset();
        let subrs = match i32::try_from(subrs_offset)? {
            0 => Index::Empty,
            offset => Index::new(
                from(offset).ok_or(FontSubsetError::MissingDictionary)?,
                false,
            )?,
        };
        let mut private = CffDict::parse(private)?.0;
        private.retain(|entry| entry.operator != CffOperator::SUBRS);
        Ok(UsedFontDict {
            position,
            entries,
            private,
            subrs: CalledSubrs::new(subrs),
        })
    }

    /// The entries of the new top dictionary, except for positions.
    fn top_entries(
        &self,
        highest_cid: u16,
        strings: &mut CffStrings,
    ) -> Result<Vec<u8>, FontSubsetError> {
        let mut dict = CffDictWriter::default();
        // A program is recognized as keyed by CID by its first operator.
        let collection = [strings.add(REGISTRY)?, strings.add(ORDERING)?, 0];
        dict.integers(CffOperator::ROS, &collection);
        let cid_count = i32::from(highest_cid).saturating_add(1);
        dict.integers(CffOperator::CID_COUNT, &[cid_count]);
        self.copy_entries(&self.top.0, &mut dict, strings)?;
        Ok(dict.finish())
    }

    /// The font dictionaries in the order of their new positions.
    fn finish_font_dicts(
        &self,
        used: BTreeMap<u16, UsedFontDict<'a>>,
        strings: &mut CffStrings,
    ) -> Result<Vec<CffFontDict<'a>>, FontSubsetError> {
        let mut used: Vec<_> = used.into_values().collect();
        used.sort_unstable_by_key(|font_dict| font_dict.position);
        used.into_iter()
            .map(|font_dict| {
                let mut dict = CffDictWriter::default();
                self.copy_entries(&font_dict.entries, &mut dict, strings)?;
                Ok(CffFontDict {
                    entries: dict.finish(),
                    private: CffPrivate {
                        entries: font_dict.private,
                        subrs: font_dict.subrs.into_called(),
                    },
                })
            })
            .collect()
    }

    /// Copies the entries that still hold in the new program, with their strings.
    fn copy_entries(
        &self,
        entries: &[CffEntry<'_>],
        dict: &mut CffDictWriter,
        strings: &mut CffStrings,
    ) -> Result<(), FontSubsetError> {
        for entry in entries {
            match entry.operator {
                CffOperator::CHARSET
                | CffOperator::ENCODING
                | CffOperator::CHAR_STRINGS
                | CffOperator::PRIVATE
                | CffOperator::ROS
                | CffOperator::CID_COUNT
                | CffOperator::FD_ARRAY
                | CffOperator::FD_SELECT => {}
                operator if operator.is_unique_id() => {}
                operator if operator.takes_string() => {
                    if let Some(string) = self.string(entry) {
                        dict.integers(operator, &[strings.add(string)?]);
                    }
                }
                _ => dict.copy(entry),
            }
        }
        Ok(())
    }

    /// The string `entry` refers to.
    fn string(&self, entry: &CffEntry<'_>) -> Option<&'a [u8]> {
        let [number] = entry.integers()?.try_into().ok()?;
        self.tables.string(read_fonts::ps::string::Sid::new(
            u16::try_from(number).ok()?,
        ))
    }
}
