//! Reading the `bfchar` and `bfrange` sections of a `/ToUnicode` CMap, recovering from
//! malformed entries.

use std::collections::HashMap;

use pdf_parser::error::ParserError;

use crate::{
    UnicodeSequence,
    cmap_parser::CMapParser,
    cmap_support::bytes_to_u32,
    cmap_token::CMapToken,
    error::CMapError,
    to_unicode_destination::{SequentialDestination, utf16_destination},
};

/// Largest number of source codes one sequential `bfrange` may map.
///
/// Source codes are up to four bytes wide, so this bounds the work and memory a
/// single malformed range such as `<00000000> <FFFFFFFF>` can demand.
const MAX_SEQUENTIAL_RANGE_SPAN: u16 = u16::MAX;

/// Parser state while reading a `beginbfchar` section.
enum BfCharState {
    NeedSource,
    NeedDestination(u32),
}

/// Parser state while reading a `beginbfrange` section.
enum BfRangeState {
    NeedStart,
    NeedEnd(u32),
    NeedValue { start: u32, end: u32 },
    Array { code: u32, end: u32 },
}

impl BfRangeState {
    /// Close a bfrange array section when `]` is encountered.
    ///
    /// # Returns
    ///
    /// The next bfrange parser state after the closing bracket.
    fn close_array(self) -> Self {
        match self {
            Self::Array { .. } => Self::NeedStart,
            state => state,
        }
    }

    /// Advance the array-entry state for a `beginbfrange` mapping.
    ///
    /// # Parameters
    ///
    /// - `code`: The current source code value.
    /// - `end`: The inclusive end of the source code range.
    ///
    /// # Returns
    ///
    /// The next array state, or `NeedStart` once the inclusive end is reached.
    fn after_array_entry(code: u32, end: u32) -> Self {
        if code >= end {
            Self::NeedStart
        } else {
            Self::Array {
                code: code.saturating_add(1),
                end,
            }
        }
    }
}

/// Reads a `/ToUnicode` CMap's mapping sections into a code-to-Unicode map.
pub(crate) struct ToUnicodeReader<'a> {
    /// Tokens of the CMap stream.
    parser: CMapParser<'a>,
    /// Mappings read so far.
    map: HashMap<u32, UnicodeSequence>,
}

impl<'a> From<&'a [u8]> for ToUnicodeReader<'a> {
    fn from(data: &'a [u8]) -> Self {
        Self {
            parser: CMapParser::from(data),
            map: HashMap::new(),
        }
    }
}

impl ToUnicodeReader<'_> {
    /// Reads every `bfchar` and `bfrange` section, skipping the PostScript around them.
    pub(crate) fn into_map(mut self) -> Result<HashMap<u32, UnicodeSequence>, CMapError> {
        while let Some(token) = self.parser.next_token_lenient()? {
            let closed = match token {
                CMapToken::BeginBfChar => self.parse_bfchar_section()?,
                CMapToken::BeginBfRange => self.parse_bfrange_section()?,
                _ => true,
            };
            if !closed {
                return Err(ParserError::UnexpectedEndOfFile.into());
            }
        }
        Ok(self.map)
    }

    /// Parse a ToUnicode `beginbfchar` section into direct mappings.
    fn parse_bfchar_section(&mut self) -> Result<bool, CMapError> {
        let mut state = BfCharState::NeedSource;

        loop {
            let Some(token) = self.parser.next_token()? else {
                return Ok(true);
            };

            let Some(next_state) = (match token {
                CMapToken::EndBfChar => return Ok(true),
                CMapToken::HexString(bytes) => Some(self.handle_bfchar_hex_token(state, &bytes)),
                _ => self.recover_bfchar_state(state)?,
            }) else {
                return Ok(false);
            };

            state = next_state;
        }
    }

    /// Parse a ToUnicode `beginbfrange` section into range mappings.
    fn parse_bfrange_section(&mut self) -> Result<bool, CMapError> {
        let mut state = BfRangeState::NeedStart;

        loop {
            let Some(token) = self.parser.next_token()? else {
                return Ok(true);
            };

            let Some(next_state) = (match token {
                CMapToken::EndBfRange => return Ok(true),
                CMapToken::HexString(bytes) => Some(self.handle_bfrange_hex_token(state, &bytes)),
                CMapToken::LeftSquareBracket => self.enter_bfrange_array(state)?,
                CMapToken::RightSquareBracket => Some(state.close_array()),
                _ => self.recover_bfrange_state(state)?,
            }) else {
                return Ok(false);
            };

            state = next_state;
        }
    }

    /// Handle one hex-string token inside a `beginbfchar` section.
    ///
    /// # Parameters
    ///
    /// - `state`: The current bfchar parser state.
    /// - `bytes`: The raw hex-string bytes from the token.
    ///
    /// # Returns
    ///
    /// The next bfchar parser state after consuming the token.
    fn handle_bfchar_hex_token(&mut self, state: BfCharState, bytes: &[u8]) -> BfCharState {
        match state {
            BfCharState::NeedSource => BfCharState::NeedDestination(bytes_to_u32(bytes)),
            BfCharState::NeedDestination(source) => {
                self.insert_mapping(source, utf16_destination(bytes));
                BfCharState::NeedSource
            }
        }
    }

    /// Insert one ToUnicode mapping, omitting destinations that decoded to nothing.
    ///
    /// # Parameters
    ///
    /// - `source`: The packed source character code to map.
    /// - `destination`: The decoded Unicode destination.
    fn insert_mapping(&mut self, source: u32, destination: UnicodeSequence) {
        if destination != UnicodeSequence::Empty {
            self.map.insert(source, destination);
        }
    }

    /// Recover bfchar state after encountering an unexpected token.
    ///
    /// # Parameters
    ///
    /// - `state`: The current bfchar parser state.
    ///
    /// # Returns
    ///
    /// The recovered state, `Ok(None)` if the section ends unexpectedly while
    /// skipping to `endbfchar`, or a [`CMapError`] if tokenization fails.
    fn recover_bfchar_state(
        &mut self,
        state: BfCharState,
    ) -> Result<Option<BfCharState>, CMapError> {
        if matches!(state, BfCharState::NeedDestination(_))
            && !self.parser.consume_until_operator(CMapToken::EndBfChar)?
        {
            return Ok(None);
        }

        Ok(Some(BfCharState::NeedSource))
    }

    /// Handle one hex-string token inside a `beginbfrange` section.
    ///
    /// # Parameters
    ///
    /// - `state`: The current bfrange parser state.
    /// - `bytes`: The raw hex-string bytes from the token.
    ///
    /// # Returns
    ///
    /// The next bfrange parser state after consuming the token.
    fn handle_bfrange_hex_token(&mut self, state: BfRangeState, bytes: &[u8]) -> BfRangeState {
        match state {
            BfRangeState::NeedStart => BfRangeState::NeedEnd(bytes_to_u32(bytes)),
            BfRangeState::NeedEnd(start) => BfRangeState::NeedValue {
                start,
                end: bytes_to_u32(bytes),
            },
            BfRangeState::NeedValue { start, end } => {
                self.insert_sequential_range(start, end, bytes);
                BfRangeState::NeedStart
            }
            BfRangeState::Array { code, end } => {
                self.insert_mapping(code, utf16_destination(bytes));
                BfRangeState::after_array_entry(code, end)
            }
        }
    }

    /// Enter a `beginbfrange` array mapping after reading `[` or recover.
    ///
    /// # Parameters
    ///
    /// - `state`: The current bfrange parser state.
    ///
    /// # Returns
    ///
    /// The next bfrange parser state, `Ok(None)` if the section cannot be
    /// recovered, or a [`CMapError`] if tokenization fails.
    fn enter_bfrange_array(
        &mut self,
        state: BfRangeState,
    ) -> Result<Option<BfRangeState>, CMapError> {
        match state {
            BfRangeState::NeedValue { start, end } => {
                Ok(Some(BfRangeState::Array { code: start, end }))
            }
            BfRangeState::Array { .. } => Ok(Some(state)),
            _ if self.parser.consume_until_operator(CMapToken::EndBfRange)? => {
                Ok(Some(BfRangeState::NeedStart))
            }
            _ => Ok(None),
        }
    }

    /// Recover bfrange state after encountering an unexpected token.
    ///
    /// # Parameters
    ///
    /// - `state`: The current bfrange parser state.
    ///
    /// # Returns
    ///
    /// The recovered state, `Ok(None)` if the section ends unexpectedly while
    /// skipping to `endbfrange`, or a [`CMapError`] if tokenization fails.
    fn recover_bfrange_state(
        &mut self,
        state: BfRangeState,
    ) -> Result<Option<BfRangeState>, CMapError> {
        match state {
            BfRangeState::NeedStart | BfRangeState::Array { .. } => Ok(Some(state)),
            _ if self.parser.consume_until_operator(CMapToken::EndBfRange)? => {
                Ok(Some(BfRangeState::NeedStart))
            }
            _ => Ok(None),
        }
    }

    /// Insert a sequential `beginbfrange` mapping into the output map.
    ///
    /// # Parameters
    ///
    /// - `start`: The first source code in the inclusive range.
    /// - `end`: The last source code in the inclusive range.
    /// - `base_bytes`: The UTF-16BE destination bytes for the first entry in
    ///   the range. Each later source code advances the final code unit by one.
    ///
    /// # Returns
    ///
    /// Nothing. Each valid sequential destination is inserted into the parser's
    /// output map. Ranges stop after [`MAX_SEQUENTIAL_RANGE_SPAN`] codes or once
    /// the destination's final code unit would overflow.
    fn insert_sequential_range(&mut self, start: u32, end: u32, base_bytes: &[u8]) {
        let destination = SequentialDestination::from(base_bytes);
        let mut code = start;
        let mut offset = 0_u16;

        while let Some(sequence) = destination.at(offset) {
            self.insert_mapping(code, sequence);
            if code >= end || offset == MAX_SEQUENTIAL_RANGE_SPAN {
                break;
            }
            code = code.saturating_add(1);
            offset = offset.saturating_add(1);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::ToUnicodeReader;

    #[test]
    fn unicode_map_skips_a_lone_right_angle_outside_sections() {
        let cmap = b"/CMapName /Adobe-Identity-UC> def\n1 beginbfchar\n<002B> <0048>\nendbfchar";

        let map = ToUnicodeReader::from(cmap.as_slice()).into_map().unwrap();

        assert_eq!(map.len(), 1);
    }

    #[test]
    fn bfchar_recovery_propagates_token_errors() {
        let mut reader = ToUnicodeReader::from(b"<41> bogus > endbfchar".as_slice());

        assert!(reader.parse_bfchar_section().is_err());
    }

    #[test]
    fn bfrange_recovery_propagates_token_errors() {
        let mut reader = ToUnicodeReader::from(b"<41> <42> bogus > endbfrange".as_slice());

        assert!(reader.parse_bfrange_section().is_err());
    }
}
