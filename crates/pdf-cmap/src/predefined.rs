//! Predefined CMaps decoded from the embedded table.
//!
//! The table in `data/predefined-cmaps.bin` is produced by the `generate-cmaps` binary from the
//! Adobe CMap resources (<https://github.com/adobe-type-tools/cmap-resources>, BSD-3-Clause).
//! The index of CMap names is decoded on first use; each CMap's mappings are decoded the first
//! time a document names it, and kept for the rest of the process.
//!
//! # Table format
//!
//! Integers are unsigned LEB128 varints of at most 32 bits. A signed delta is stored as its
//! magnitude shifted left by one, with the low bit set when the delta is negative.
//!
//! - Header: the magic bytes `PCMP`, a format version byte, and the CMap count.
//! - Each CMap, sorted by name: the name length and bytes, the `usecmap` CMap as its index plus
//!   one (zero when there is none), the writing mode byte, the body length, and the body.
//! - Body: the codespace count and, per codespace, its start, end and byte length; the range
//!   count and, per range, its start as a delta from the previous range's end, its length minus
//!   one, and its first CID as a signed delta from the previous range's first CID; the
//!   single-code count and, per code, the code as a delta from the previous code and its CID as a
//!   signed delta from the previous CID.

use std::{collections::BTreeSet, sync::OnceLock};

use crate::{
    Cid, CodeRange, CodeRanges, WritingMode, cmap_support::Type0CodeMap, error::CMapError,
};

/// The embedded predefined CMap table.
static TABLE_BYTES: &[u8] = include_bytes!("../data/predefined-cmaps.bin");

/// Magic bytes that start the table.
const TABLE_MAGIC: &[u8] = b"PCMP";

/// Table format version this decoder reads.
const TABLE_VERSION: u8 = 1;

/// Sequential code-to-CID range, from the predefined table or an embedded CMap.
#[derive(Debug, Clone, Copy)]
pub struct GeneratedCidRange {
    /// Packed big-endian inclusive source start code.
    pub start: u32,
    /// Packed big-endian inclusive source end code.
    pub end: u32,
    /// First CID in the sequential destination range.
    pub cid_start: u16,
}

/// Valid input byte range of a predefined CMap.
#[derive(Debug, Clone, Copy)]
struct PredefinedCodeSpaceRange {
    /// Packed big-endian inclusive start code.
    start: u32,
    /// Packed big-endian inclusive end code.
    end: u32,
    /// Source code byte length.
    len: u8,
}

/// Explicit code-to-CID mapping of a predefined CMap.
#[derive(Debug, Clone, Copy)]
struct PredefinedCidChar {
    /// Packed big-endian source code.
    code: u32,
    /// Destination CID.
    cid: u16,
}

/// Decoded codespaces and mappings of one predefined CMap.
#[derive(Debug)]
struct PredefinedCMapBody {
    /// Valid input byte ranges.
    code_space_ranges: Vec<PredefinedCodeSpaceRange>,
    /// Sequential code-to-CID ranges sorted by source start.
    cid_ranges: Vec<GeneratedCidRange>,
    /// Explicit code-to-CID mappings sorted by source code.
    cid_chars: Vec<PredefinedCidChar>,
}

/// One CMap in the table index; its body is decoded on first use.
#[derive(Debug)]
struct PredefinedCMapEntry {
    /// CMap resource name.
    name: &'static [u8],
    /// Index of the base CMap named through `usecmap`.
    use_cmap: Option<usize>,
    /// Writing mode declared by the CMap.
    writing_mode: WritingMode,
    /// Encoded body.
    body_bytes: &'static [u8],
    /// Body decoded on first use; `None` when the encoded body is malformed.
    body: OnceLock<Option<PredefinedCMapBody>>,
    /// CID-to-Unicode inversion of the chain rooted at this CMap, built on first use.
    cid_to_unicode: OnceLock<PredefinedCidToUnicode>,
}

/// CID-to-Unicode table inverted from a predefined Unicode CMap.
///
/// Character collections number their CIDs densely, so the table holds one slot per CID up to
/// the largest mapped one.
#[derive(Debug)]
pub struct PredefinedCidToUnicode {
    /// Unicode value of each CID, indexed by CID.
    chars: Box<[Option<char>]>,
}

/// The decoded index of the embedded table.
#[derive(Debug)]
struct PredefinedTable {
    /// CMaps sorted by name.
    entries: Vec<PredefinedCMapEntry>,
}

/// Reads varints and byte runs from the embedded table.
struct TableReader {
    /// Bytes not read yet.
    bytes: &'static [u8],
}

/// A resolved predefined CMap and its `UseCMap` fallback chain.
#[derive(Debug, Clone)]
pub struct PredefinedCMap {
    /// Index entry of the root CMap, which caches the chain's CID-to-Unicode table.
    root: &'static PredefinedCMapEntry,
    /// Root map followed by its `UseCMap` fallbacks in lookup order.
    maps: Vec<&'static PredefinedCMapBody>,
    /// Writing mode declared by the root CMap.
    writing_mode: WritingMode,
    /// Sorted, deduplicated code lengths cached once when the chain is resolved.
    ///
    /// Keeping this slice avoids rebuilding and allocating a set for every streamed character.
    code_lengths: Vec<usize>,
}

impl PredefinedCMap {
    /// Resolves a predefined CMap by name and precomputes its decoding shape.
    ///
    /// `UseCMap` dependencies are retained in lookup order and cycles or missing
    /// dependencies are rejected. Accepted code lengths are merged once across the complete chain
    /// for allocation-free streaming decode calls.
    pub fn from_name(name: &[u8]) -> Result<Option<Self>, CMapError> {
        let table = PredefinedTable::shared().ok_or(CMapError::InvalidPredefinedCMapTable)?;
        let Some(root) = table.find(name) else {
            return Ok(None);
        };

        let mut maps = vec![root.body()?];
        let mut seen = BTreeSet::new();
        seen.insert(root.name);

        let mut current = root;
        while let Some(index) = current.use_cmap {
            let Some(next) = table.entries.get(index) else {
                return Err(CMapError::InvalidType0EncodingCMap(format!(
                    "missing UseCMap dependency of {:?}",
                    current.name
                )));
            };
            if !seen.insert(next.name) {
                return Err(CMapError::InvalidType0EncodingCMap(format!(
                    "recursive UseCMap reference for {:?}",
                    next.name
                )));
            }
            maps.push(next.body()?);
            current = next;
        }

        let code_lengths = maps
            .iter()
            .flat_map(|map| &map.code_space_ranges)
            .map(|range| usize::from(range.len))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();

        Ok(Some(Self {
            root,
            maps,
            writing_mode: root.writing_mode,
            code_lengths,
        }))
    }

    /// Return the writing mode declared by the root CMap.
    pub fn writing_mode(&self) -> WritingMode {
        self.writing_mode
    }

    /// Returns the best-effort CID-to-Unicode table inverted from this Unicode CMap chain.
    ///
    /// The table is built the first time any document asks for it and shared afterwards.
    pub fn cid_to_unicode(&self) -> &'static PredefinedCidToUnicode {
        self.root
            .cid_to_unicode
            .get_or_init(|| self.invert_to_unicode())
    }

    /// Inverts the chain into a CID-indexed table, letting the root override its fallbacks.
    fn invert_to_unicode(&self) -> PredefinedCidToUnicode {
        let len = self
            .maps
            .iter()
            .filter_map(|map| map.max_cid())
            .max()
            .map_or(0, |cid| usize::from(cid).saturating_add(1));
        let mut chars = vec![None; len].into_boxed_slice();
        for map in self.maps.iter().rev() {
            map.write_unicode(&mut chars);
        }
        PredefinedCidToUnicode { chars }
    }
}

impl PredefinedCidToUnicode {
    /// Returns the Unicode value of `cid`, if the collection maps one.
    #[must_use]
    pub fn get(&self, cid: Cid) -> Option<char> {
        self.chars
            .get(usize::try_from(cid.0).ok()?)
            .copied()
            .flatten()
    }
}

impl Type0CodeMap for PredefinedCMap {
    /// Return all code lengths accepted by this CMap chain.
    fn allowed_code_lengths(&self) -> &[usize] {
        &self.code_lengths
    }

    /// Return whether a packed code is valid for a byte length in this CMap chain.
    fn has_code_space(&self, code: u32, len: usize) -> bool {
        self.maps.iter().any(|map| {
            map.code_space_ranges.iter().any(|range| {
                usize::from(range.len) == len && range.start <= code && code <= range.end
            })
        })
    }

    /// Resolve one packed source code to a CID through root and fallback maps.
    fn map_code_to_cid(&self, code: u32) -> Option<u16> {
        for map in &self.maps {
            if let Some(cid) = map.find_cid_char(code) {
                return Some(cid);
            }
            if let Some(cid) = map
                .cid_ranges
                .covering(code)
                .and_then(|(range, offset)| range.cid_at(offset))
            {
                return Some(cid);
            }
        }
        None
    }
}

impl PredefinedTable {
    /// Returns the table index, decoding it on first use; `None` when the table is malformed.
    fn shared() -> Option<&'static Self> {
        static TABLE: OnceLock<Option<PredefinedTable>> = OnceLock::new();
        TABLE
            .get_or_init(|| TableReader { bytes: TABLE_BYTES }.read_table())
            .as_ref()
    }

    /// Finds a CMap by resource name.
    fn find(&self, name: &[u8]) -> Option<&PredefinedCMapEntry> {
        self.entries
            .binary_search_by(|entry| entry.name.cmp(name))
            .ok()
            .and_then(|index| self.entries.get(index))
    }
}

impl PredefinedCMapEntry {
    /// Returns the decoded body, decoding it on first use.
    fn body(&self) -> Result<&PredefinedCMapBody, CMapError> {
        self.body
            .get_or_init(|| {
                TableReader {
                    bytes: self.body_bytes,
                }
                .read_body()
            })
            .as_ref()
            .ok_or(CMapError::InvalidPredefinedCMapTable)
    }
}

impl PredefinedCMapBody {
    /// Returns the largest CID this CMap maps to.
    fn max_cid(&self) -> Option<u16> {
        let range_cids = self.cid_ranges.iter().map(|range| {
            let len = u16::try_from(range.end.saturating_sub(range.start)).unwrap_or(u16::MAX);
            range.cid_start.saturating_add(len)
        });
        let char_cids = self.cid_chars.iter().map(|entry| entry.cid);
        range_cids.chain(char_cids).max()
    }

    /// Writes the inverse of each mapping into `chars`: ranges first, then single codes.
    fn write_unicode(&self, chars: &mut [Option<char>]) {
        let range_pairs = self
            .cid_ranges
            .iter()
            .flat_map(|range| (range.start..=range.end).zip(range.cid_start..=u16::MAX));
        let char_pairs = self.cid_chars.iter().map(|entry| (entry.code, entry.cid));
        for (code, cid) in range_pairs.chain(char_pairs) {
            if let (Some(c), Some(slot)) = (char::from_u32(code), chars.get_mut(usize::from(cid))) {
                *slot = Some(c);
            }
        }
    }

    /// Finds an explicit code-to-CID mapping.
    fn find_cid_char(&self, code: u32) -> Option<u16> {
        self.cid_chars
            .binary_search_by_key(&code, |entry| entry.code)
            .ok()
            .and_then(|index| self.cid_chars.get(index).map(|entry| entry.cid))
    }
}

impl TableReader {
    /// Reads the header and the index of every CMap.
    fn read_table(mut self) -> Option<PredefinedTable> {
        if self.take(TABLE_MAGIC.len())? != TABLE_MAGIC || self.byte()? != TABLE_VERSION {
            return None;
        }
        let count = self.count()?;
        let entries = (0..count)
            .map(|_| self.read_entry())
            .collect::<Option<Vec<_>>>()?;
        self.bytes.is_empty().then_some(PredefinedTable { entries })
    }

    /// Reads one CMap's index entry and takes its encoded body.
    fn read_entry(&mut self) -> Option<PredefinedCMapEntry> {
        let name_len = self.count()?;
        let name = self.take(name_len)?;
        let use_cmap = self.count()?.checked_sub(1);
        let writing_mode = match self.byte()? {
            0 => WritingMode::Horizontal,
            1 => WritingMode::Vertical,
            _ => return None,
        };
        let body_len = self.count()?;
        Some(PredefinedCMapEntry {
            name,
            use_cmap,
            writing_mode,
            body_bytes: self.take(body_len)?,
            body: OnceLock::new(),
            cid_to_unicode: OnceLock::new(),
        })
    }

    /// Reads one CMap body: codespaces, sequential ranges, then single codes.
    fn read_body(mut self) -> Option<PredefinedCMapBody> {
        let code_space_count = self.count()?;
        let code_space_ranges = (0..code_space_count)
            .map(|_| {
                Some(PredefinedCodeSpaceRange {
                    start: self.varint()?,
                    end: self.varint()?,
                    len: self.byte()?,
                })
            })
            .collect::<Option<Vec<_>>>()?;

        let range_count = self.count()?;
        let mut cid_ranges = Vec::with_capacity(range_count.min(self.bytes.len()));
        let mut previous = GeneratedCidRange {
            start: 0,
            end: 0,
            cid_start: 0,
        };
        for _ in 0..range_count {
            let start = previous.end.checked_add(self.varint()?)?;
            previous = GeneratedCidRange {
                start,
                end: start.checked_add(self.varint()?)?,
                cid_start: self.signed_delta(previous.cid_start)?,
            };
            cid_ranges.push(previous);
        }

        let char_count = self.count()?;
        let mut cid_chars = Vec::with_capacity(char_count.min(self.bytes.len()));
        let mut previous = PredefinedCidChar { code: 0, cid: 0 };
        for _ in 0..char_count {
            previous = PredefinedCidChar {
                code: previous.code.checked_add(self.varint()?)?,
                cid: self.signed_delta(previous.cid)?,
            };
            cid_chars.push(previous);
        }

        self.bytes.is_empty().then_some(PredefinedCMapBody {
            code_space_ranges,
            cid_ranges,
            cid_chars,
        })
    }

    /// Reads one byte.
    fn byte(&mut self) -> Option<u8> {
        let (&first, rest) = self.bytes.split_first()?;
        self.bytes = rest;
        Some(first)
    }

    /// Takes the next `len` bytes.
    fn take(&mut self, len: usize) -> Option<&'static [u8]> {
        let (taken, rest) = self.bytes.split_at_checked(len)?;
        self.bytes = rest;
        Some(taken)
    }

    /// Reads an unsigned LEB128 varint of at most 32 bits.
    fn varint(&mut self) -> Option<u32> {
        let mut value = 0u32;
        for shift in (0..32).step_by(7) {
            let byte = self.byte()?;
            let bits = u32::from(byte & 0x7F);
            if bits.checked_shl(shift)?.checked_shr(shift)? != bits {
                return None;
            }
            value |= bits.checked_shl(shift)?;
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }

    /// Reads a varint used as an element count or byte length.
    fn count(&mut self) -> Option<usize> {
        usize::try_from(self.varint()?).ok()
    }

    /// Reads a signed delta and applies it to `previous`.
    fn signed_delta(&mut self, previous: u16) -> Option<u16> {
        let encoded = self.varint()?;
        let magnitude = u16::try_from(encoded.checked_shr(1)?).ok()?;
        if encoded & 1 == 0 {
            previous.checked_add(magnitude)
        } else {
            previous.checked_sub(magnitude)
        }
    }
}

impl GeneratedCidRange {
    /// Returns the CID mapped from the code `offset` places past the range start.
    pub(crate) fn cid_at(&self, offset: u32) -> Option<u16> {
        self.cid_start.checked_add(u16::try_from(offset).ok()?)
    }
}

impl CodeRange for GeneratedCidRange {
    fn first(&self) -> u32 {
        self.start
    }

    fn last(&self) -> u32 {
        self.end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn japan1_cid_to_unicode_includes_half_width_ascii_and_space_variants() {
        let map = PredefinedCMap::from_name(b"UniJIS-UCS2-HW-H")
            .unwrap()
            .unwrap()
            .cid_to_unicode();

        assert_eq!(map.get(Cid(231)), Some(' '));
        assert_eq!(map.get(Cid(633)), Some('\u{2003}'));
    }
}
