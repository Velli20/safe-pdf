//! Reading the PostScript source of a Type0 encoding CMap.

use crate::{
    WritingMode,
    cmap_body::{CidChar, CidRange, CodeSpaceRange},
    cmap_parser::CMapParser,
    cmap_token::CMapToken,
    error::CMapError,
};

/// Reads a CID destination token of a mapping section.
type CidDestination = fn(&CMapToken) -> Result<u16, CMapError>;

/// Codespaces, mappings and metadata read from a Type0 CMap's source, before normalization.
#[derive(Debug, Default)]
pub(crate) struct Type0CMapSource {
    /// Name given by `/CMapName`.
    pub(crate) name: Option<Vec<u8>>,
    /// Name of the base CMap given to `usecmap`.
    pub(crate) use_cmap: Option<Vec<u8>>,
    /// Direction declared by `/WMode`.
    pub(crate) writing_mode: WritingMode,
    /// Codespace ranges in source order.
    pub(crate) code_space_ranges: Vec<CodeSpaceRange>,
    /// `cidrange` and sequential `bfrange` entries in source order.
    pub(crate) cid_ranges: Vec<CidRange>,
    /// `cidchar`, `bfchar` and `bfrange` array entries in source order.
    pub(crate) cid_chars: Vec<CidChar>,
}

impl TryFrom<&[u8]> for Type0CMapSource {
    type Error = CMapError;

    /// Reads the mapping sections and metadata, skipping the PostScript around them.
    fn try_from(data: &[u8]) -> Result<Self, Self::Error> {
        let mut parser = CMapParser::from(data);
        let mut source = Self::default();
        let mut previous_name = None;
        while let Some(token) = parser.next_token_lenient()? {
            previous_name = source.read_token(&mut parser, token, previous_name)?;
        }
        Ok(source)
    }
}

impl Type0CMapSource {
    /// Applies one top-level token, returning it when it is a name an `usecmap` may follow.
    fn read_token(
        &mut self,
        parser: &mut CMapParser<'_>,
        token: CMapToken,
        previous_name: Option<Vec<u8>>,
    ) -> Result<Option<Vec<u8>>, CMapError> {
        match token {
            CMapToken::Name(name) if name == b"CMapName" => {
                if let Some(CMapToken::Name(name)) = parser.next_token_lenient()? {
                    self.name = Some(name);
                }
            }
            CMapToken::Name(name) if name == b"WMode" => {
                let mode = parser.expect_integer_token("invalid /WMode value")?;
                self.writing_mode = WritingMode::from(mode);
            }
            CMapToken::Name(name) => return Ok(Some(name)),
            CMapToken::UseCMap => self.use_cmap = previous_name,
            CMapToken::BeginCodeSpaceRange => self.read_code_space_ranges(parser)?,
            CMapToken::BeginCidChar => {
                self.read_cid_chars(parser, &CMapToken::EndCidChar, CMapToken::u16_from_integer)?;
            }
            CMapToken::BeginBfChar => {
                self.read_cid_chars(parser, &CMapToken::EndBfChar, CMapToken::u16_from_bytes)?;
            }
            CMapToken::BeginCidRange => {
                self.read_cid_ranges(parser, &CMapToken::EndCidRange, CMapToken::u16_from_integer)?;
            }
            CMapToken::BeginBfRange => {
                self.read_cid_ranges(parser, &CMapToken::EndBfRange, CMapToken::u16_from_bytes)?;
            }
            _ => {}
        }
        Ok(None)
    }

    /// Reads `start end` pairs up to `endcodespacerange`.
    fn read_code_space_ranges(&mut self, parser: &mut CMapParser<'_>) -> Result<(), CMapError> {
        while let Some(start) = parser.next_section_token(&CMapToken::EndCodeSpaceRange)? {
            let CMapToken::HexString(start_bytes) = &start else {
                return Err(CMapError::InvalidCMapU32Bytes);
            };
            let len =
                u8::try_from(start_bytes.len()).map_err(|_| CMapError::InvalidCMapU32Bytes)?;
            self.code_space_ranges.push(CodeSpaceRange {
                start: start.u32_from_bytes()?,
                end: parser.expect_token()?.u32_from_bytes()?,
                len,
            });
        }
        Ok(())
    }

    /// Reads `code cid` pairs up to `end`.
    fn read_cid_chars(
        &mut self,
        parser: &mut CMapParser<'_>,
        end: &CMapToken,
        cid: CidDestination,
    ) -> Result<(), CMapError> {
        while let Some(code) = parser.next_section_token(end)? {
            self.cid_chars.push(CidChar {
                code: code.u32_from_bytes()?,
                cid: cid(&parser.expect_token()?)?,
            });
        }
        Ok(())
    }

    /// Reads `start end cid` entries up to `end`; a `[` destination lists one CID per code.
    fn read_cid_ranges(
        &mut self,
        parser: &mut CMapParser<'_>,
        end: &CMapToken,
        cid: CidDestination,
    ) -> Result<(), CMapError> {
        while let Some(start) = parser.next_section_token(end)? {
            let start = start.u32_from_bytes()?;
            let end = parser.expect_token()?.u32_from_bytes()?;
            match parser.expect_token()? {
                CMapToken::LeftSquareBracket => {
                    self.read_cid_array(parser, start..=end, cid)?;
                }
                destination => self.cid_ranges.push(CidRange {
                    start,
                    end,
                    cid_start: cid(&destination)?,
                }),
            }
        }
        Ok(())
    }

    /// Reads one CID per code of `codes` up to `]`, ignoring CIDs past the last code.
    fn read_cid_array(
        &mut self,
        parser: &mut CMapParser<'_>,
        mut codes: std::ops::RangeInclusive<u32>,
        cid: CidDestination,
    ) -> Result<(), CMapError> {
        while let Some(destination) = parser.next_section_token(&CMapToken::RightSquareBracket)? {
            let cid = cid(&destination)?;
            if let Some(code) = codes.next() {
                self.cid_chars.push(CidChar { code, cid });
            }
        }
        Ok(())
    }
}
