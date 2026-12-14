//! Predefined CMaps resolved from the embedded table, with their `usecmap` fallback chains.

use std::collections::BTreeSet;

use crate::{
    Cid, WritingMode,
    cmap_body::CMapBody,
    cmap_support::Type0CodeMap,
    error::CMapError,
    predefined_table::{PredefinedCMapEntry, PredefinedTable},
};

/// CID-to-Unicode table inverted from a predefined Unicode CMap.
///
/// Character collections number their CIDs densely, so the table holds one slot per CID up to
/// the largest mapped one.
#[derive(Debug)]
pub struct PredefinedCidToUnicode {
    /// Unicode value of each CID, indexed by CID.
    chars: Box<[Option<char>]>,
}

/// A resolved predefined CMap and its `UseCMap` fallback chain.
#[derive(Debug, Clone)]
pub struct PredefinedCMap {
    /// Index entry of the root CMap, which caches the chain's CID-to-Unicode table.
    root: &'static PredefinedCMapEntry,
    /// Root map followed by its `UseCMap` fallbacks in lookup order.
    maps: Vec<&'static CMapBody>,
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
            .flat_map(|map| map.code_lengths())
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
            .get_or_init(|| self.invert(CMapBody::write_unicode))
    }

    /// Returns the CID-to-Unicode table inverted from this CMap chain's printable one-byte
    /// ASCII codes.
    ///
    /// A character collection's EUC or Big5 CMap maps those codes to its half-width Latin
    /// CIDs, which its Unicode CMaps leave unmapped. The table is built the first time any
    /// document asks for it and shared afterwards.
    pub fn ascii_cid_to_unicode(&self) -> &'static PredefinedCidToUnicode {
        self.root
            .ascii_to_unicode
            .get_or_init(|| self.invert(CMapBody::write_ascii))
    }

    /// Inverts the chain into a CID-indexed table with `write`, letting the root override its
    /// fallbacks.
    fn invert(&self, write: fn(&CMapBody, &mut [Option<char>])) -> PredefinedCidToUnicode {
        let len = self
            .maps
            .iter()
            .filter_map(|map| map.max_cid())
            .max()
            .map_or(0, |cid| usize::from(cid).saturating_add(1));
        let mut chars = vec![None; len].into_boxed_slice();
        for map in self.maps.iter().rev() {
            write(map, &mut chars);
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
        self.maps.iter().any(|map| map.has_code_space(code, len))
    }

    /// Resolve one packed source code to a CID through root and fallback maps.
    fn map_code_to_cid(&self, code: u32) -> Option<u16> {
        self.maps.iter().find_map(|map| map.map_code(code))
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
