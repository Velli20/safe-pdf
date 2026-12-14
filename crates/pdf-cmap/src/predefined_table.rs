//! The embedded predefined CMap table: its format, decoder and encoder.
//!
//! The table in `data/predefined-cmaps.bin` is produced by `cargo xtask generate-cmaps` from the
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

use std::sync::OnceLock;

use crate::{
    WritingMode,
    cmap_body::{CMapBody, CidChar, CidRange, CodeSpaceRange},
    error::CMapError,
    predefined::PredefinedCidToUnicode,
};

/// The embedded predefined CMap table.
static TABLE_BYTES: &[u8] = include_bytes!("../data/predefined-cmaps.bin");

/// Magic bytes that start the table.
pub(crate) const TABLE_MAGIC: &[u8] = b"PCMP";

/// Table format version this decoder reads.
pub(crate) const TABLE_VERSION: u8 = 1;

/// Writing mode byte of a horizontal CMap.
pub(crate) const WRITING_MODE_HORIZONTAL: u8 = 0;

/// Writing mode byte of a vertical CMap.
pub(crate) const WRITING_MODE_VERTICAL: u8 = 1;

/// One CMap in the table index; its body is decoded on first use.
#[derive(Debug)]
pub(crate) struct PredefinedCMapEntry {
    /// CMap resource name.
    pub(crate) name: &'static [u8],
    /// Index of the base CMap named through `usecmap`.
    pub(crate) use_cmap: Option<usize>,
    /// Writing mode declared by the CMap.
    pub(crate) writing_mode: WritingMode,
    /// Encoded body.
    body_bytes: &'static [u8],
    /// Body decoded on first use; `None` when the encoded body is malformed.
    body: OnceLock<Option<CMapBody>>,
    /// CID-to-Unicode inversion of the chain rooted at this CMap, built on first use.
    pub(crate) cid_to_unicode: OnceLock<PredefinedCidToUnicode>,
    /// CID-to-Unicode inversion of the chain's one-byte ASCII codes, built on first use.
    pub(crate) ascii_to_unicode: OnceLock<PredefinedCidToUnicode>,
}

/// The decoded index of the embedded table.
#[derive(Debug)]
pub(crate) struct PredefinedTable {
    /// CMaps sorted by name.
    pub(crate) entries: Vec<PredefinedCMapEntry>,
}

/// Reads varints and byte runs from the embedded table.
struct TableReader {
    /// Bytes not read yet.
    bytes: &'static [u8],
}

impl PredefinedTable {
    /// Returns the table index, decoding it on first use; `None` when the table is malformed.
    pub(crate) fn shared() -> Option<&'static Self> {
        static TABLE: OnceLock<Option<PredefinedTable>> = OnceLock::new();
        TABLE
            .get_or_init(|| TableReader { bytes: TABLE_BYTES }.read_table())
            .as_ref()
    }

    /// Finds a CMap by resource name.
    pub(crate) fn find(&self, name: &[u8]) -> Option<&PredefinedCMapEntry> {
        self.entries
            .binary_search_by(|entry| entry.name.cmp(name))
            .ok()
            .and_then(|index| self.entries.get(index))
    }
}

impl PredefinedCMapEntry {
    /// Returns the decoded body, decoding it on first use.
    pub(crate) fn body(&self) -> Result<&CMapBody, CMapError> {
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
            WRITING_MODE_HORIZONTAL => WritingMode::Horizontal,
            WRITING_MODE_VERTICAL => WritingMode::Vertical,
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
            ascii_to_unicode: OnceLock::new(),
        })
    }

    /// Reads one CMap body: codespaces, sequential ranges, then single codes.
    fn read_body(mut self) -> Option<CMapBody> {
        let code_space_count = self.count()?;
        let code_space_ranges = (0..code_space_count)
            .map(|_| {
                Some(CodeSpaceRange {
                    start: self.varint()?,
                    end: self.varint()?,
                    len: self.byte()?,
                })
            })
            .collect::<Option<Vec<_>>>()?;

        let range_count = self.count()?;
        let mut cid_ranges = Vec::with_capacity(range_count.min(self.bytes.len()));
        let mut previous = CidRange {
            start: 0,
            end: 0,
            cid_start: 0,
        };
        for _ in 0..range_count {
            let start = previous.end.checked_add(self.varint()?)?;
            previous = CidRange {
                start,
                end: start.checked_add(self.varint()?)?,
                cid_start: self.signed_delta(previous.cid_start)?,
            };
            cid_ranges.push(previous);
        }

        let char_count = self.count()?;
        let mut cid_chars = Vec::with_capacity(char_count.min(self.bytes.len()));
        let mut previous = CidChar { code: 0, cid: 0 };
        for _ in 0..char_count {
            previous = CidChar {
                code: previous.code.checked_add(self.varint()?)?,
                cid: self.signed_delta(previous.cid)?,
            };
            cid_chars.push(previous);
        }

        self.bytes.is_empty().then_some(CMapBody {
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
