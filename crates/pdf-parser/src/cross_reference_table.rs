use std::collections::BTreeMap;

use pdf_object_reader::cross_reference_table::{CrossReferenceEntryType, CrossReferenceTable};
use pdf_tokenizer::{Token, TokenKind};
use thiserror::Error;

use crate::{error::ParserError, parser::PdfParser};

const XREF_KEYWORD: &[u8] = b"xref";

/// Represents an error that can occur while parsing a cross-reference table.
#[derive(Debug, PartialEq, Error)]
pub enum CrossReferenceTableError {
    #[error("Invalid cross-reference status character: '{0}'")]
    InvalidCrossReferenceStatus(char),
    #[error("Missing status in cross-reference entry")]
    MissingStatus,
}

/// One `offset generation status` row of a traditional cross-reference table.
pub struct CrossReferenceRow {
    /// The object's byte offset, or the next free object number for a free row.
    byte_offset: usize,
    /// The generation number. Rows can carry values past the 65535 that a reference can
    /// name, so it is wider than [`u16`].
    generation: u32,
    /// Whether the status is `n`; `f` and `o` (old) rows are free.
    in_use: bool,
}

impl CrossReferenceRow {
    /// Returns whether this is the `0000000000 65535 f` row that heads the free list at
    /// object zero.
    fn is_free_list_head(&self) -> bool {
        !self.in_use && self.byte_offset == 0 && self.generation == u32::from(u16::MAX)
    }

    /// Returns the entry this row declares.
    ///
    /// An in-use row whose generation is above 65535 declares an object no reference can
    /// name, so it reads as free like a free row.
    pub fn entry(&self) -> CrossReferenceEntryType {
        if !self.in_use {
            return CrossReferenceEntryType::Free;
        }
        match u16::try_from(self.generation) {
            Ok(generation_number) => CrossReferenceEntryType::Normal {
                byte_offset: self.byte_offset,
                generation_number,
            },
            Err(_) => CrossReferenceEntryType::Free,
        }
    }
}

impl PdfParser<'_> {
    /// Parses an `xref` keyword, its subsections and the trailer that follows them.
    pub fn parse_cross_reference_table(&mut self) -> Result<CrossReferenceTable, ParserError> {
        self.read_keyword(XREF_KEYWORD)?;
        self.cross_reference_table_after_keyword()
    }

    /// Parses the subsections and trailer of a cross-reference table whose `xref` keyword
    /// has been read.
    pub(crate) fn cross_reference_table_after_keyword(
        &mut self,
    ) -> Result<CrossReferenceTable, ParserError> {
        let entries = self.parse_cross_reference_subsections()?;
        let trailer = self.parse_trailer()?;

        Ok(CrossReferenceTable::new(entries, trailer))
    }

    /// Parses the contiguous subsections that follow an `xref` keyword.
    pub fn parse_cross_reference_subsections(
        &mut self,
    ) -> Result<BTreeMap<u32, CrossReferenceEntryType>, ParserError> {
        let mut entries = BTreeMap::new();
        while self.next_is_number() {
            entries.extend(self.parse_cross_reference_subsection()?);
        }
        Ok(entries)
    }

    /// Parses one subsection header and its declared rows, numbering the entries they
    /// declare.
    ///
    /// Some producers start a later subsection with object zero's free-list head; that
    /// row numbers object zero and the rest start at the declared first number.
    fn parse_cross_reference_subsection(
        &mut self,
    ) -> Result<impl Iterator<Item = (u32, CrossReferenceEntryType)>, ParserError> {
        let first: u32 = self.read_number()?;
        let count: usize = self.read_number()?;
        let rows = (0..count)
            .map(|_| self.parse_cross_reference_row())
            .collect::<Result<Vec<_>, _>>()?;

        let leads_with_free_list_head = first > 0
            && rows
                .first()
                .is_some_and(CrossReferenceRow::is_free_list_head);
        let numbers = leads_with_free_list_head
            .then_some(0)
            .into_iter()
            .chain(first..=u32::MAX);
        Ok(numbers.zip(rows).map(|(number, row)| (number, row.entry())))
    }

    /// Parses one `offset generation status` row.
    pub fn parse_cross_reference_row(&mut self) -> Result<CrossReferenceRow, ParserError> {
        let byte_offset = self.read_number()?;
        let generation = self.read_number()?;
        let in_use = self.read_row_status()?;

        Ok(CrossReferenceRow {
            byte_offset,
            generation,
            in_use,
        })
    }

    /// Reads the status letter that ends a row: `n` is in use, `f` and `o` are free.
    ///
    /// Only the letter belongs to the row; regular characters glued to it are left for
    /// the next row.
    fn read_row_status(&mut self) -> Result<bool, CrossReferenceTableError> {
        let status = match self.lexer.next_token() {
            Ok(Some(Token {
                kind: TokenKind::Keyword(word),
                start,
                ..
            })) => {
                if word.len() > 1 {
                    self.lexer.seek(start.saturating_add(1));
                }
                word.first().copied()
            }
            _ => None,
        };

        match status {
            Some(b'n') => Ok(true),
            Some(b'f' | b'o') => Ok(false),
            Some(status) if status.is_ascii_alphabetic() => Err(
                CrossReferenceTableError::InvalidCrossReferenceStatus(char::from(status)),
            ),
            _ => Err(CrossReferenceTableError::MissingStatus),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {

    use super::*;

    #[test]
    fn test_parse_valid_xref_section() {
        let data = b"xref\n0 2\n0000000000 65535 f\n0000000017 00000 n\ntrailer\n<< /Size 2 >>\nstartxref\n0\n";
        let mut parser = PdfParser::from(data.as_slice());
        let table = parser.parse_cross_reference_table().unwrap();
        assert_eq!(table.entries.len(), 2);

        let entry0 = &table.entries[&0];
        assert!(entry0.is_free());

        let entry1 = &table.entries[&1];
        assert!(entry1.is_normal());
        assert_eq!(entry1.byte_offset(), Some(17));
    }

    #[test]
    fn test_parse_missing_entries() {
        let data = b"xref\n0 2\n0000000000 65535 f\n";
        let mut parser = PdfParser::from(data.as_slice());

        let result = parser.parse_cross_reference_table();
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_empty_xref_section() {
        let data = b"xref\n0 0\ntrailer\n<< /Size 0 >>\nstartxref\n0\n";
        let mut parser = PdfParser::from(data.as_slice());

        let table = parser.parse_cross_reference_table().unwrap();
        assert!(table.entries.is_empty());
    }

    #[test]
    fn test_parse_multiple_sections() {
        let data = b"xref\n00 2\n
        0000000000 65535 f
        0000000017 00000 n
        4 2
        0000001000 00000 n
        0000001100 00000 n
        trailer\n<< /Size 6 >>\nstartxref\n0\n";

        let mut parser = PdfParser::from(data.as_slice());
        let table = parser.parse_cross_reference_table().unwrap();
        assert_eq!(table.entries.len(), 4);
        assert!(table.entries.contains_key(&0));
        assert!(table.entries.contains_key(&1));
        assert!(table.entries.contains_key(&4));
        assert!(table.entries.contains_key(&5));
    }

    #[test]
    fn test_parse_xref_section_with_comment_between_entries() {
        let data = b"xref\n0 3\n0000000000 65535 f\n0000000017 00000 n\n% comment between rows\n0000000081 00000 n\ntrailer\n<< /Size 3 >>\nstartxref\n0\n";
        let mut parser = PdfParser::from(data.as_slice());

        let table = parser.parse_cross_reference_table().unwrap();

        assert_eq!(table.entries.len(), 3);
        assert!(table.entries[&0].is_free());
        assert_eq!(table.entries[&1].byte_offset(), Some(17));
        assert_eq!(table.entries[&2].byte_offset(), Some(81));
    }

    #[test]
    fn test_parse_old_xref_entry_as_free() {
        let data = b"xref\n1 1\n0000000017 00000 o\ntrailer\n<< /Size 2 >>\nstartxref\n0\n";
        let mut parser = PdfParser::from(data.as_slice());

        let table = parser.parse_cross_reference_table().unwrap();

        assert!(table.entries[&1].is_free());
    }

    #[test]
    fn test_parse_xref_entry_with_generation_above_u16_as_free() {
        let data = b"xref\n0 2\n0000000006 65536 f \n0000000017 00000 n \ntrailer\n<< /Size 2 >>\n";
        let mut parser = PdfParser::from(data.as_slice());

        let table = parser.parse_cross_reference_table().unwrap();

        assert!(table.entries[&0].is_free());
        assert_eq!(table.entries[&1].byte_offset(), Some(17));
    }

    #[test]
    fn test_parse_xref_entry_rejects_invalid_status() {
        let data = b"xref\n0 1\n0000000000 65535 x\n";
        let mut parser = PdfParser::from(data.as_slice());

        let error = parser.parse_cross_reference_table().unwrap_err();

        assert_eq!(
            error,
            ParserError::CrossReferenceTableError(
                CrossReferenceTableError::InvalidCrossReferenceStatus('x')
            )
        );
    }

    #[test]
    fn test_parse_xref_entry_requires_status() {
        let data = b"xref\n0 1\n0000000000 65535";
        let mut parser = PdfParser::from(data.as_slice());

        let error = parser.parse_cross_reference_table().unwrap_err();

        assert_eq!(
            error,
            ParserError::CrossReferenceTableError(CrossReferenceTableError::MissingStatus)
        );
    }

    #[test]
    fn test_parse_subsection_uses_declared_range() {
        let data = b"xref\n4 2\n0000000017 00000 n\n0000000081 00000 n\ntrailer\n<< >>\n";
        let table = PdfParser::from(data.as_slice())
            .parse_cross_reference_table()
            .unwrap();

        assert_eq!(table.entries[&4].byte_offset(), Some(17));
        assert_eq!(table.entries[&5].byte_offset(), Some(81));
    }

    #[test]
    fn test_parse_subsection_handles_leading_free_object_zero() {
        let data = b"xref\n4 3\n0000000000 65535 f\n0000000017 00000 n\n0000000081 00000 n\ntrailer\n<< >>\n";
        let table = PdfParser::from(data.as_slice())
            .parse_cross_reference_table()
            .unwrap();

        assert!(table.entries[&0].is_free());
        assert_eq!(table.entries[&4].byte_offset(), Some(17));
        assert_eq!(table.entries[&5].byte_offset(), Some(81));
    }
}
