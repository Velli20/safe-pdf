//! Assembly of CFF programs keyed by CID.

use crate::{
    cff_dict::{CffDictWriter, CffEntry, CffOperator},
    font_subset_error::FontSubsetError,
};

/// The program header: version 1.0, a header of four bytes and offsets of four bytes.
const HEADER: [u8; 4] = [1, 0, 4, 4];
/// The size of an offset in an index.
const OFFSET_SIZE: u8 = 4;
/// The number of strings every program knows without listing them.
const STANDARD_STRINGS: usize = 391;

/// The strings of a program, which dictionaries refer to by number.
#[derive(Debug, Default)]
pub(crate) struct CffStrings(Vec<Vec<u8>>);

impl CffStrings {
    /// Adds `string` and returns its number.
    pub(crate) fn add(&mut self, string: &[u8]) -> Result<i32, FontSubsetError> {
        let number = STANDARD_STRINGS.saturating_add(self.0.len());
        self.0.push(string.to_vec());
        Ok(i32::try_from(number)?)
    }
}

/// A private dictionary with the subroutines only its glyphs call.
#[derive(Debug)]
pub(crate) struct CffPrivate<'a> {
    /// The entries, except for the position of the subroutines.
    pub(crate) entries: Vec<CffEntry<'a>>,
    /// The subroutines. Those not called are empty, since calls depend on their number.
    pub(crate) subrs: Vec<&'a [u8]>,
}

/// The properties shared by a group of glyphs.
#[derive(Debug)]
pub(crate) struct CffFontDict<'a> {
    /// The encoded entries, except for the position of the private dictionary.
    pub(crate) entries: Vec<u8>,
    /// The private dictionary.
    pub(crate) private: CffPrivate<'a>,
}

/// A glyph of a program.
#[derive(Debug)]
pub(crate) struct CffGlyph<'a> {
    /// The CID.
    pub(crate) cid: u16,
    /// The position of its font dictionary.
    pub(crate) font_dict: u8,
    /// The outline.
    pub(crate) outline: &'a [u8],
}

/// The parts of a CFF program keyed by CID.
#[derive(Debug)]
pub(crate) struct CffProgram<'a> {
    /// The PostScript name.
    pub(crate) name: &'a [u8],
    /// The encoded entries of the top dictionary, except for positions.
    pub(crate) top_entries: Vec<u8>,
    /// The strings the dictionaries refer to.
    pub(crate) strings: CffStrings,
    /// The subroutines all glyphs can call. Those not called are empty.
    pub(crate) global_subrs: Vec<&'a [u8]>,
    /// The font dictionaries.
    pub(crate) font_dicts: Vec<CffFontDict<'a>>,
    /// The glyphs, starting with `.notdef`, in ascending order of CID.
    pub(crate) glyphs: Vec<CffGlyph<'a>>,
}

/// Positions of the parts that the top dictionary refers to.
#[derive(Debug, Default)]
struct TopOffsets {
    /// The charset.
    charset: i32,
    /// The assignment of glyphs to font dictionaries.
    fd_select: i32,
    /// The outlines.
    char_strings: i32,
    /// The font dictionaries.
    fd_array: i32,
}

impl CffProgram<'_> {
    /// Writes the program.
    pub(crate) fn write(&self) -> Result<Vec<u8>, FontSubsetError> {
        let mut leading = HEADER.to_vec();
        write_index(&mut leading, &[self.name])?;
        let mut shared = Vec::new();
        write_index(&mut shared, &self.strings.0)?;
        write_index(&mut shared, &self.global_subrs)?;

        // The top dictionary precedes what it refers to, but its size does not depend on
        // the positions.
        let mut output = leading.clone();
        write_index(&mut output, &[self.top_dict(&TopOffsets::default())])?;
        output.extend_from_slice(&shared);
        let offsets = self.write_body(&mut output)?;

        let mut start = leading;
        write_index(&mut start, &[self.top_dict(&offsets)])?;
        output.splice(..start.len(), start);
        Ok(output)
    }

    /// Appends the parts the top dictionary refers to.
    fn write_body(&self, output: &mut Vec<u8>) -> Result<TopOffsets, FontSubsetError> {
        let charset = i32::try_from(output.len())?;
        output.push(0);
        // The first glyph is always `.notdef`, so it is not listed.
        for glyph in self.glyphs.iter().skip(1) {
            output.extend_from_slice(&glyph.cid.to_be_bytes());
        }

        let fd_select = i32::try_from(output.len())?;
        output.push(0);
        output.extend(self.glyphs.iter().map(|glyph| glyph.font_dict));

        let char_strings = i32::try_from(output.len())?;
        let outlines: Vec<_> = self.glyphs.iter().map(|glyph| glyph.outline).collect();
        write_index(output, &outlines)?;

        let font_dicts = self
            .font_dicts
            .iter()
            .map(|font_dict| {
                let offset = i32::try_from(output.len())?;
                let size = font_dict.private.write(output)?;
                let mut dict = CffDictWriter::default();
                dict.integers(CffOperator::PRIVATE, &[size, offset]);
                Ok([font_dict.entries.as_slice(), &dict.finish()].concat())
            })
            .collect::<Result<Vec<_>, FontSubsetError>>()?;
        let fd_array = i32::try_from(output.len())?;
        write_index(output, &font_dicts)?;
        Ok(TopOffsets {
            charset,
            fd_select,
            char_strings,
            fd_array,
        })
    }

    /// The top dictionary.
    fn top_dict(&self, offsets: &TopOffsets) -> Vec<u8> {
        let mut dict = CffDictWriter::default();
        dict.integers(CffOperator::CHARSET, &[offsets.charset]);
        dict.integers(CffOperator::FD_SELECT, &[offsets.fd_select]);
        dict.integers(CffOperator::CHAR_STRINGS, &[offsets.char_strings]);
        dict.integers(CffOperator::FD_ARRAY, &[offsets.fd_array]);
        [self.top_entries.as_slice(), &dict.finish()].concat()
    }
}

impl CffPrivate<'_> {
    /// Appends the dictionary and, right after it, its subroutines. Returns the size of the
    /// dictionary.
    fn write(&self, output: &mut Vec<u8>) -> Result<i32, FontSubsetError> {
        let encode = |subrs_offset: Option<i32>| {
            let mut dict = CffDictWriter::default();
            for entry in &self.entries {
                dict.copy(entry);
            }
            if let Some(offset) = subrs_offset {
                dict.integers(CffOperator::SUBRS, &[offset]);
            }
            dict.finish()
        };
        if self.subrs.is_empty() {
            let dict = encode(None);
            output.extend_from_slice(&dict);
            return Ok(i32::try_from(dict.len())?);
        }
        let size = i32::try_from(encode(Some(0)).len())?;
        output.extend_from_slice(&encode(Some(size)));
        write_index(output, &self.subrs)?;
        Ok(size)
    }
}

/// Appends an index of `items`.
fn write_index(output: &mut Vec<u8>, items: &[impl AsRef<[u8]>]) -> Result<(), FontSubsetError> {
    let count = u16::try_from(items.len())?;
    output.extend_from_slice(&count.to_be_bytes());
    if items.is_empty() {
        return Ok(());
    }
    output.push(OFFSET_SIZE);
    // Offsets count from the byte before the items.
    let mut offset = 1_usize;
    output.extend_from_slice(&u32::try_from(offset)?.to_be_bytes());
    for item in items {
        offset = offset.saturating_add(item.as_ref().len());
        output.extend_from_slice(&u32::try_from(offset)?.to_be_bytes());
    }
    for item in items {
        output.extend_from_slice(item.as_ref());
    }
    Ok(())
}
