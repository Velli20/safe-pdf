//! Encoding Adobe CMap resources into the predefined table read by [`crate::predefined`].

use std::collections::BTreeMap;

use crate::{
    WritingMode,
    cmap_body::{CMapBody, CidChar, CidRange, CodeSpaceRange},
    error::CMapError,
    predefined_table::{
        TABLE_MAGIC, TABLE_VERSION, WRITING_MODE_HORIZONTAL, WRITING_MODE_VERTICAL,
    },
    type0_parser::Type0CMapSource,
};

/// Key whose presence marks a file as a CMap resource.
const CMAP_NAME_KEY: &[u8] = b"/CMapName";

/// One Adobe CMap resource read for the predefined table.
#[derive(Debug)]
pub struct PredefinedCMapResource {
    /// Name given by `/CMapName`.
    name: Vec<u8>,
    /// Name of the base CMap given to `usecmap`.
    use_cmap: Option<Vec<u8>>,
    /// Direction declared by `/WMode`.
    writing_mode: WritingMode,
    /// Codespaces and mappings, compressed into sequential runs.
    body: CMapBody,
}

/// The CMaps of a predefined table, sorted by name with one CMap per name.
#[derive(Debug)]
pub struct PredefinedTableCMaps(Vec<PredefinedCMapResource>);

/// Appends the table format's varints to a byte buffer.
#[derive(Default)]
struct TableWriter {
    bytes: Vec<u8>,
}

impl PredefinedCMapResource {
    /// Reads an Adobe CMap resource, or returns `None` when the file names no CMap.
    pub fn parse(data: &[u8]) -> Result<Option<Self>, CMapError> {
        if !data
            .windows(CMAP_NAME_KEY.len())
            .any(|window| window == CMAP_NAME_KEY)
        {
            return Ok(None);
        }
        let source = Type0CMapSource::try_from(data)?;
        let Some(name) = source.name.clone().filter(|name| !name.is_empty()) else {
            return Ok(None);
        };
        let mappings = source.expanded_mappings()?;
        Ok(Some(Self {
            name,
            use_cmap: source.use_cmap,
            writing_mode: source.writing_mode,
            body: CMapBody::compressed(source.code_space_ranges, &mappings),
        }))
    }
}

impl FromIterator<PredefinedCMapResource> for PredefinedTableCMaps {
    /// Sorts the CMaps by name, keeping the first CMap of each name.
    fn from_iter<I: IntoIterator<Item = PredefinedCMapResource>>(cmaps: I) -> Self {
        let mut cmaps: Vec<_> = cmaps.into_iter().collect();
        cmaps.sort_by(|left, right| left.name.cmp(&right.name));
        cmaps.dedup_by(|later, kept| later.name == kept.name);
        Self(cmaps)
    }
}

impl PredefinedTableCMaps {
    /// Returns the number of CMaps in the table.
    #[must_use]
    pub fn count(&self) -> usize {
        self.0.len()
    }

    /// Encodes the table: the header, then each CMap's index entry and body.
    pub fn encode(&self) -> Result<Vec<u8>, CMapError> {
        let mut writer = TableWriter::default();
        writer.bytes.extend_from_slice(TABLE_MAGIC);
        writer.bytes.push(TABLE_VERSION);
        writer.write_count(self.0.len())?;
        for cmap in &self.0 {
            writer.write_entry(cmap, self.use_cmap_index(cmap)?)?;
        }
        Ok(writer.bytes)
    }

    /// Returns the `usecmap` base of `cmap` as its index plus one, or zero when it has none.
    fn use_cmap_index(&self, cmap: &PredefinedCMapResource) -> Result<usize, CMapError> {
        let Some(base) = &cmap.use_cmap else {
            return Ok(0);
        };
        self.0
            .binary_search_by(|other| other.name.cmp(base))
            .ok()
            .and_then(|index| index.checked_add(1))
            .ok_or_else(|| {
                CMapError::InvalidType0EncodingCMap(format!(
                    "{} uses missing CMap {}",
                    String::from_utf8_lossy(&cmap.name),
                    String::from_utf8_lossy(base)
                ))
            })
    }
}

impl Type0CMapSource {
    /// Expands every mapping into one entry per code; single codes override ranges.
    fn expanded_mappings(&self) -> Result<BTreeMap<u32, u16>, CMapError> {
        let mut mappings = BTreeMap::new();
        for range in &self.cid_ranges {
            if range.start > range.end {
                return Err(CMapError::InvalidType0EncodingCMap(
                    "range start is greater than end".to_string(),
                ));
            }
            for code in range.start..=range.end {
                let cid = code
                    .checked_sub(range.start)
                    .and_then(|offset| range.cid_at(offset))
                    .ok_or_else(|| {
                        CMapError::InvalidType0EncodingCMap(
                            "CID range destination overflow".to_string(),
                        )
                    })?;
                mappings.insert(code, cid);
            }
        }
        mappings.extend(self.cid_chars.iter().map(|entry| (entry.code, entry.cid)));
        Ok(mappings)
    }
}

impl CMapBody {
    /// Compresses per-code mappings into sequential runs; runs of one code become single codes.
    fn compressed(code_space_ranges: Vec<CodeSpaceRange>, mappings: &BTreeMap<u32, u16>) -> Self {
        let mut runs: Vec<CidRange> = Vec::new();
        for (&code, &cid) in mappings {
            match runs.last_mut() {
                Some(run)
                    if run.end.checked_add(1) == Some(code)
                        && code
                            .checked_sub(run.start)
                            .and_then(|offset| run.cid_at(offset))
                            == Some(cid) =>
                {
                    run.end = code;
                }
                _ => runs.push(CidRange {
                    start: code,
                    end: code,
                    cid_start: cid,
                }),
            }
        }
        Self {
            code_space_ranges,
            cid_ranges: runs
                .iter()
                .filter(|run| run.start != run.end)
                .copied()
                .collect(),
            cid_chars: runs
                .iter()
                .filter(|run| run.start == run.end)
                .map(|run| CidChar {
                    code: run.start,
                    cid: run.cid_start,
                })
                .collect(),
        }
    }
}

impl TableWriter {
    /// Writes one CMap's index entry followed by its length-prefixed body.
    fn write_entry(
        &mut self,
        cmap: &PredefinedCMapResource,
        use_cmap_index: usize,
    ) -> Result<(), CMapError> {
        self.write_count(cmap.name.len())?;
        self.bytes.extend_from_slice(&cmap.name);
        self.write_count(use_cmap_index)?;
        self.bytes.push(match cmap.writing_mode {
            WritingMode::Horizontal => WRITING_MODE_HORIZONTAL,
            WritingMode::Vertical => WRITING_MODE_VERTICAL,
        });

        let mut body = TableWriter::default();
        body.write_body(&cmap.body)?;
        self.write_count(body.bytes.len())?;
        self.bytes.extend_from_slice(&body.bytes);
        Ok(())
    }

    /// Writes one CMap body: codespaces, sequential ranges, then single codes.
    fn write_body(&mut self, body: &CMapBody) -> Result<(), CMapError> {
        self.write_count(body.code_space_ranges.len())?;
        for range in &body.code_space_ranges {
            self.write_varint(range.start);
            self.write_varint(range.end);
            self.bytes.push(range.len);
        }

        self.write_count(body.cid_ranges.len())?;
        let mut previous = CidRange {
            start: 0,
            end: 0,
            cid_start: 0,
        };
        for range in &body.cid_ranges {
            self.write_varint(
                range
                    .start
                    .checked_sub(previous.end)
                    .ok_or(CMapError::InvalidPredefinedCMapTable)?,
            );
            self.write_varint(
                range
                    .end
                    .checked_sub(range.start)
                    .ok_or(CMapError::InvalidPredefinedCMapTable)?,
            );
            self.write_signed_delta(previous.cid_start, range.cid_start);
            previous = *range;
        }

        self.write_count(body.cid_chars.len())?;
        let mut previous = CidChar { code: 0, cid: 0 };
        for entry in &body.cid_chars {
            self.write_varint(
                entry
                    .code
                    .checked_sub(previous.code)
                    .ok_or(CMapError::InvalidPredefinedCMapTable)?,
            );
            self.write_signed_delta(previous.cid, entry.cid);
            previous = *entry;
        }
        Ok(())
    }

    /// Writes an unsigned LEB128 varint.
    fn write_varint(&mut self, mut value: u32) {
        loop {
            let [low, ..] = value.to_le_bytes();
            let low = low & 0x7F;
            value >>= 7;
            if value == 0 {
                self.bytes.push(low);
                return;
            }
            self.bytes.push(low | 0x80);
        }
    }

    /// Writes an element count or byte length as a varint.
    fn write_count(&mut self, count: usize) -> Result<(), CMapError> {
        self.write_varint(u32::try_from(count).map_err(|_| CMapError::InvalidPredefinedCMapTable)?);
        Ok(())
    }

    /// Writes `next - previous` as a magnitude with the sign in the low bit.
    fn write_signed_delta(&mut self, previous: u16, next: u16) {
        let magnitude = u32::from(next.abs_diff(previous)) << 1;
        self.write_varint(if next >= previous {
            magnitude
        } else {
            magnitude | 1
        });
    }
}
