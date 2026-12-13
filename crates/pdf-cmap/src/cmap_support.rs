use crate::{Cid, CidMapping, PdfCode};

/// Packs a big-endian byte slice into a `u32`.
pub(crate) fn bytes_to_u32(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0u32, |value, byte| {
        value.checked_shl(8).unwrap_or(0) | u32::from(*byte)
    })
}

/// Shared lookup contract for Type0 encoding CMaps.
pub(crate) trait Type0CodeMap {
    /// Returns all source-code byte lengths accepted by this CMap, in ascending order.
    fn allowed_code_lengths(&self) -> &[usize];

    /// Returns whether the packed source `code` of `len` bytes is in a codespace of this CMap.
    fn has_code_space(&self, code: u32, len: usize) -> bool;

    /// Maps one packed source code to its CID, or `None` when no mapping exists.
    fn map_code_to_cid(&self, code: u32) -> Option<u16>;

    /// Decodes the first source code of `text` by its longest valid code-space match.
    ///
    /// Unknown or unmapped input yields CID 0. Non-empty input always consumes at least one
    /// byte, so repeated calls cannot stall a streaming decoder. Empty input returns `None`.
    fn decode_next(&self, text: &[u8]) -> Option<CidMapping> {
        for len in self.allowed_code_lengths().iter().rev() {
            let Some(source) = text
                .get(..*len)
                .and_then(|bytes| PdfCode::try_from(bytes).ok())
            else {
                continue;
            };

            if self.has_code_space(source.value(), *len) {
                let cid = self.map_code_to_cid(source.value()).unwrap_or(0);
                return Some(CidMapping {
                    source,
                    cid: Cid(u32::from(cid)),
                });
            }
        }
        let source = PdfCode::try_from(text.get(..1)?).ok()?;
        Some(CidMapping {
            source,
            cid: Cid(0),
        })
    }
}
