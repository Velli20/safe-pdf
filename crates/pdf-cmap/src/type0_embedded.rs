use std::collections::{BTreeSet, HashMap};

use crate::{
    CodeRanges, WritingMode,
    cmap_body::{CidRange, CodeSpaceRange},
    cmap_support::Type0CodeMap,
    code_range,
    error::CMapError,
    type0_parser::Type0CMapSource,
};

/// Parsed data for an embedded Type0 encoding CMap stream.
///
/// Single codes stay in a hash map: embedded CMaps of subset fonts list thousands of scattered
/// `cidchar` entries, where hashing beats the binary search used by the predefined table.
#[derive(Debug, Clone)]
pub struct EmbeddedCMap {
    /// Inclusive source-code ranges accepted by the CMap.
    code_space_ranges: Vec<CodeSpaceRange>,
    /// Sorted, deduplicated source-code widths of the codespaces.
    code_lengths: Vec<usize>,
    /// Explicit source-code-to-CID entries.
    cid_chars: HashMap<u32, u16>,
    /// Sequential source-code-to-CID ranges, sorted and disjoint.
    cid_ranges: Vec<CidRange>,
    /// Direction declared by `/WMode`.
    writing_mode: WritingMode,
}

impl EmbeddedCMap {
    /// Returns the writing direction parsed from `/WMode`.
    pub(crate) fn writing_mode(&self) -> WritingMode {
        self.writing_mode
    }
}

impl Type0CodeMap for EmbeddedCMap {
    fn allowed_code_lengths(&self) -> &[usize] {
        &self.code_lengths
    }

    fn has_code_space(&self, code: u32, len: usize) -> bool {
        self.code_space_ranges
            .iter()
            .any(|range| range.contains(code, len))
    }

    fn map_code_to_cid(&self, code: u32) -> Option<u16> {
        if let Some(cid) = self.cid_chars.get(&code) {
            return Some(*cid);
        }
        let (range, offset) = self.cid_ranges.covering(code)?;
        range.cid_at(offset)
    }
}

impl TryFrom<&[u8]> for EmbeddedCMap {
    type Error = CMapError;

    /// Parse an embedded Type0 encoding CMap stream from raw bytes.
    fn try_from(data: &[u8]) -> Result<Self, Self::Error> {
        Self::try_from(Type0CMapSource::try_from(data)?)
    }
}

impl TryFrom<Type0CMapSource> for EmbeddedCMap {
    type Error = CMapError;

    /// Normalizes the source for lookup: single codes win over ranges, the last mapping of a
    /// code wins, and of overlapping ranges the lower-starting one wins.
    fn try_from(source: Type0CMapSource) -> Result<Self, Self::Error> {
        if source.code_space_ranges.is_empty() {
            return Err(CMapError::InvalidType0EncodingCMap(
                "missing codespace ranges".to_string(),
            ));
        }
        let code_lengths = source
            .code_space_ranges
            .iter()
            .map(|range| usize::from(range.len))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        Ok(Self {
            code_space_ranges: source.code_space_ranges,
            code_lengths,
            cid_chars: source
                .cid_chars
                .iter()
                .map(|entry| (entry.code, entry.cid))
                .collect(),
            cid_ranges: code_range::disjoint(source.cid_ranges),
            writing_mode: source.writing_mode,
        })
    }
}
