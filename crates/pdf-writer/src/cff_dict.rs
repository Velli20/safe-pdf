//! Dictionaries of CFF programs.

use crate::font_subset_error::FontSubsetError;

/// The operator byte that announces a second one.
const ESCAPE: u8 = 12;
/// The operand byte that precedes a two-byte integer.
const SHORT_INTEGER: u8 = 28;
/// The operand byte that precedes a four-byte integer.
const LONG_INTEGER: u8 = 29;
/// The operand byte that precedes a decimal number.
const DECIMAL: u8 = 30;

/// An operator of a CFF dictionary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CffOperator {
    /// An operator of one byte.
    Basic(u8),
    /// An operator of two bytes, the first being an escape.
    Escaped(u8),
}

impl CffOperator {
    /// Where the character names or CIDs of the glyphs are.
    pub(crate) const CHARSET: Self = Self::Basic(15);
    /// Where the codes of the glyphs are.
    pub(crate) const ENCODING: Self = Self::Basic(16);
    /// Where the outlines are.
    pub(crate) const CHAR_STRINGS: Self = Self::Basic(17);
    /// The size and position of the private dictionary.
    pub(crate) const PRIVATE: Self = Self::Basic(18);
    /// Where the local subroutines are, from the start of the private dictionary.
    pub(crate) const SUBRS: Self = Self::Basic(19);
    /// The registry, ordering and supplement of a program keyed by CID.
    pub(crate) const ROS: Self = Self::Escaped(30);
    /// One more than the highest CID.
    pub(crate) const CID_COUNT: Self = Self::Escaped(34);
    /// Where the font dictionaries are.
    pub(crate) const FD_ARRAY: Self = Self::Escaped(36);
    /// Where the font dictionary of each glyph is given.
    pub(crate) const FD_SELECT: Self = Self::Escaped(37);

    /// Whether the operand identifies a string.
    pub(crate) fn takes_string(self) -> bool {
        matches!(self, Self::Basic(0..=4) | Self::Escaped(0 | 21 | 22 | 38))
    }

    /// Whether the operator identifies the original program, which a subset is not.
    pub(crate) fn is_unique_id(self) -> bool {
        matches!(self, Self::Basic(13) | Self::Escaped(14))
    }
}

/// An operator with its encoded operands.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CffEntry<'a> {
    /// The operator.
    pub(crate) operator: CffOperator,
    /// The operands as they are in the program.
    operands: &'a [u8],
}

impl CffEntry<'_> {
    /// The operands, if all are integers.
    pub(crate) fn integers(&self) -> Option<Vec<i32>> {
        let mut integers = Vec::new();
        let mut rest = self.operands;
        while !rest.is_empty() {
            let (integer, following) = match *rest {
                [SHORT_INTEGER, a, b, ref following @ ..] => {
                    (i32::from(i16::from_be_bytes([a, b])), following)
                }
                [LONG_INTEGER, a, b, c, d, ref following @ ..] => {
                    (i32::from_be_bytes([a, b, c, d]), following)
                }
                [byte @ 32..=246, ref following @ ..] => {
                    (i32::from(byte).checked_sub(139)?, following)
                }
                [byte @ 247..=250, low, ref following @ ..] => {
                    let high = i32::from(byte).checked_sub(247)?.checked_mul(256)?;
                    let magnitude = high.checked_add(i32::from(low))?;
                    (magnitude.checked_add(108)?, following)
                }
                [byte @ 251..=254, low, ref following @ ..] => {
                    let high = i32::from(byte).checked_sub(251)?.checked_mul(256)?;
                    let magnitude = high.checked_add(i32::from(low))?;
                    (magnitude.checked_add(108)?.checked_neg()?, following)
                }
                _ => return None,
            };
            integers.push(integer);
            rest = following;
        }
        Some(integers)
    }
}

/// The entries of a CFF dictionary.
#[derive(Debug, Clone)]
pub(crate) struct CffDict<'a>(pub(crate) Vec<CffEntry<'a>>);

impl<'a> CffDict<'a> {
    /// Splits `data` into entries.
    pub(crate) fn parse(data: &'a [u8]) -> Result<Self, FontSubsetError> {
        let mut entries = Vec::new();
        let mut operands = data;
        let mut operands_len = 0_usize;
        while let Some(rest) = operands.get(operands_len..)
            && let [byte, following @ ..] = rest
        {
            let token_len = match *byte {
                ESCAPE => 2,
                SHORT_INTEGER => 3,
                LONG_INTEGER => 5,
                // Two digits per byte; the digit 15 ends the number.
                DECIMAL => following
                    .iter()
                    .position(|digits| digits & 0x0F == 0x0F || digits >> 4 == 0x0F)
                    .and_then(|last| last.checked_add(2))
                    .ok_or(FontSubsetError::TruncatedDictionary)?,
                247..=254 => 2,
                _ => 1,
            };
            let operator = match rest {
                [ESCAPE, second, ..] => Some(CffOperator::Escaped(*second)),
                [first @ 0..=21, ..] => Some(CffOperator::Basic(*first)),
                _ => None,
            };
            let token_end = operands_len.saturating_add(token_len);
            let following = operands
                .get(token_end..)
                .ok_or(FontSubsetError::TruncatedDictionary)?;
            let Some(operator) = operator else {
                operands_len = token_end;
                continue;
            };
            entries.push(CffEntry {
                operator,
                operands: operands
                    .get(..operands_len)
                    .ok_or(FontSubsetError::TruncatedDictionary)?,
            });
            operands = following;
            operands_len = 0;
        }
        Ok(Self(entries))
    }

    /// The integer operands of `operator`.
    pub(crate) fn integers(&self, operator: CffOperator) -> Option<Vec<i32>> {
        self.0
            .iter()
            .find(|entry| entry.operator == operator)?
            .integers()
    }
}

/// Encodes a CFF dictionary.
#[derive(Debug, Default)]
pub(crate) struct CffDictWriter {
    /// The entries so far.
    data: Vec<u8>,
}

impl CffDictWriter {
    /// Adds an entry as it is in another program.
    pub(crate) fn copy(&mut self, entry: &CffEntry<'_>) {
        self.data.extend_from_slice(entry.operands);
        self.operator(entry.operator);
    }

    /// Adds an entry with integer operands. Each takes the same space whatever its value,
    /// so the size of a dictionary is known before the positions in it are.
    pub(crate) fn integers(&mut self, operator: CffOperator, operands: &[i32]) {
        for operand in operands {
            self.data.push(LONG_INTEGER);
            self.data.extend_from_slice(&operand.to_be_bytes());
        }
        self.operator(operator);
    }

    /// The encoded dictionary.
    pub(crate) fn finish(self) -> Vec<u8> {
        self.data
    }

    /// Ends an entry.
    fn operator(&mut self, operator: CffOperator) {
        match operator {
            CffOperator::Basic(byte) => self.data.push(byte),
            CffOperator::Escaped(byte) => self.data.extend_from_slice(&[ESCAPE, byte]),
        }
    }
}
