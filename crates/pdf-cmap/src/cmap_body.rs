//! Codespaces and code-to-CID mappings shared by embedded and predefined Type0 CMaps.

use crate::{CodeRange, CodeRanges};

/// Valid input byte range of a CMap for one source code width.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CodeSpaceRange {
    /// Packed big-endian inclusive start code.
    pub(crate) start: u32,
    /// Packed big-endian inclusive end code.
    pub(crate) end: u32,
    /// Source code byte length.
    pub(crate) len: u8,
}

/// Sequential code-to-CID range.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CidRange {
    /// Packed big-endian inclusive source start code.
    pub(crate) start: u32,
    /// Packed big-endian inclusive source end code.
    pub(crate) end: u32,
    /// First CID in the sequential destination range.
    pub(crate) cid_start: u16,
}

/// Explicit code-to-CID mapping.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CidChar {
    /// Packed big-endian source code.
    pub(crate) code: u32,
    /// Destination CID.
    pub(crate) cid: u16,
}

/// Codespaces and mappings of one Type0 CMap, without its `usecmap` fallbacks.
#[derive(Debug, Clone)]
pub(crate) struct CMapBody {
    /// Valid input byte ranges.
    pub(crate) code_space_ranges: Vec<CodeSpaceRange>,
    /// Sequential code-to-CID ranges, sorted by source start and disjoint.
    pub(crate) cid_ranges: Vec<CidRange>,
    /// Explicit code-to-CID mappings, sorted by source code with one entry per code.
    pub(crate) cid_chars: Vec<CidChar>,
}

impl CodeSpaceRange {
    /// Returns whether the packed `code` of `len` bytes lies in this range.
    pub(crate) fn contains(&self, code: u32, len: usize) -> bool {
        usize::from(self.len) == len && self.start <= code && code <= self.end
    }
}

impl CidRange {
    /// Returns the CID mapped from the code `offset` places past the range start.
    pub(crate) fn cid_at(&self, offset: u32) -> Option<u16> {
        self.cid_start.checked_add(u16::try_from(offset).ok()?)
    }

    /// Returns the largest CID this range maps to.
    fn last_cid(&self) -> u16 {
        let len = u16::try_from(self.end.saturating_sub(self.start)).unwrap_or(u16::MAX);
        self.cid_start.saturating_add(len)
    }
}

impl CodeRange for CidRange {
    fn first(&self) -> u32 {
        self.start
    }

    fn last(&self) -> u32 {
        self.end
    }
}

impl CMapBody {
    /// Returns whether a packed code of `len` bytes is in one of this CMap's codespaces.
    pub(crate) fn has_code_space(&self, code: u32, len: usize) -> bool {
        self.code_space_ranges
            .iter()
            .any(|range| range.contains(code, len))
    }

    /// Returns the source code byte lengths of this CMap's codespaces, possibly repeated.
    pub(crate) fn code_lengths(&self) -> impl Iterator<Item = usize> {
        self.code_space_ranges
            .iter()
            .map(|range| usize::from(range.len))
    }

    /// Maps a packed source code to its CID, preferring explicit mappings over ranges.
    pub(crate) fn map_code(&self, code: u32) -> Option<u16> {
        if let Ok(index) = self
            .cid_chars
            .binary_search_by_key(&code, |entry| entry.code)
        {
            return self.cid_chars.get(index).map(|entry| entry.cid);
        }
        let (range, offset) = self.cid_ranges.covering(code)?;
        range.cid_at(offset)
    }

    /// Returns the largest CID this CMap maps to.
    pub(crate) fn max_cid(&self) -> Option<u16> {
        let range_cids = self.cid_ranges.iter().map(CidRange::last_cid);
        let char_cids = self.cid_chars.iter().map(|entry| entry.cid);
        range_cids.chain(char_cids).max()
    }

    /// Every code-to-CID mapping: ranges expanded first, then single codes.
    fn mappings(&self) -> impl Iterator<Item = CidChar> + '_ {
        let range_mappings = self.cid_ranges.iter().flat_map(|range| {
            (range.start..=range.end)
                .zip(range.cid_start..=u16::MAX)
                .map(|(code, cid)| CidChar { code, cid })
        });
        range_mappings.chain(self.cid_chars.iter().copied())
    }

    /// Writes the inverse of each mapping into `chars`: ranges first, then single codes.
    pub(crate) fn write_unicode(&self, chars: &mut [Option<char>]) {
        self.mappings()
            .for_each(|mapping| mapping.write_unicode(chars));
    }

    /// Writes the inverse of each printable one-byte ASCII mapping into `chars`.
    ///
    /// An EUC or Big5 CMap's one-byte codes are ASCII, so they name the characters of the
    /// half-width CIDs they select; its multibyte codes are not Unicode and are skipped.
    pub(crate) fn write_ascii(&self, chars: &mut [Option<char>]) {
        self.mappings()
            .filter(|mapping| (0x20..=0x7E).contains(&mapping.code))
            .for_each(|mapping| mapping.write_unicode(chars));
    }
}

impl CidChar {
    /// Records the code as the Unicode value of its CID in `chars`.
    fn write_unicode(self, chars: &mut [Option<char>]) {
        if let Some(character) = char::from_u32(self.code)
            && let Some(slot) = chars.get_mut(usize::from(self.cid))
        {
            *slot = Some(character);
        }
    }
}
