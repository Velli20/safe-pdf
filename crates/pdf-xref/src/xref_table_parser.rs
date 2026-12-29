//! Parsing of traditional cross-reference tables and trailers.
//!
//! Cross-reference streams, the other form of a section, are decoded by [`crate::xref_stream`].

use std::collections::BTreeMap;

use pdf_object_reader::{ObjectReadError, object_kind::ObjectKind, object_variant::ObjectVariant};
use pdf_parser::parser::PdfParser;

use crate::{
    cross_reference_table::{CrossReferenceEntryType, CrossReferenceTable},
    error::XrefError,
    trailer::Trailer,
};

/// Begins a cross-reference table.
pub(crate) const XREF_KEYWORD: &[u8] = b"xref";
/// Begins the dictionary that follows a table.
pub(crate) const TRAILER_KEYWORD: &[u8] = b"trailer";
/// Begins the offset of a revision's newest section, at the end of the revision.
pub(crate) const STARTXREF_KEYWORD: &[u8] = b"startxref";

/// One `offset generation status` row of a traditional cross-reference table.
pub(crate) struct CrossReferenceRow {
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
    pub(crate) fn entry(&self) -> CrossReferenceEntryType {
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

/// Parses the parts of a traditional cross-reference section, from the cursor of a parser.
pub(crate) struct XrefTableParser<'parser, 'input> {
    parser: &'parser mut PdfParser<'input>,
}

impl<'parser, 'input> XrefTableParser<'parser, 'input> {
    /// Parses with `parser`, moving its cursor.
    pub(crate) fn new(parser: &'parser mut PdfParser<'input>) -> Self {
        Self { parser }
    }

    /// Parses an `xref` keyword, its subsections and the trailer that follows them.
    pub(crate) fn table(&mut self) -> Result<CrossReferenceTable, XrefError> {
        self.parser.read_keyword(XREF_KEYWORD)?;
        let entries = self.subsections()?;
        let trailer = self.trailer()?;

        Ok(CrossReferenceTable::new(entries, trailer))
    }

    /// Parses the contiguous subsections that follow an `xref` keyword.
    pub(crate) fn subsections(
        &mut self,
    ) -> Result<BTreeMap<u32, CrossReferenceEntryType>, XrefError> {
        let mut entries = BTreeMap::new();
        while self.parser.next_is_number() {
            entries.extend(self.subsection()?);
        }
        Ok(entries)
    }

    /// Parses one subsection header and its declared rows, numbering the entries they
    /// declare.
    ///
    /// Some producers start a later subsection with object zero's free-list head; that
    /// row numbers object zero and the rest start at the declared first number.
    fn subsection(
        &mut self,
    ) -> Result<impl Iterator<Item = (u32, CrossReferenceEntryType)> + use<>, XrefError> {
        let first: u32 = self.parser.read_number()?;
        let count: usize = self.parser.read_number()?;
        let rows = (0..count)
            .map(|_| self.row())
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
    pub(crate) fn row(&mut self) -> Result<CrossReferenceRow, XrefError> {
        let byte_offset = self.parser.read_number()?;
        let generation = self.parser.read_number()?;
        let in_use = self.row_status()?;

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
    fn row_status(&mut self) -> Result<bool, XrefError> {
        self.parser.skip_whitespace_and_comments();
        match self.parser.read_byte() {
            Some(b'n') => Ok(true),
            Some(b'f' | b'o') => Ok(false),
            Some(status) if status.is_ascii_alphabetic() => {
                Err(XrefError::InvalidEntryStatus(char::from(status)))
            }
            _ => Err(XrefError::MissingEntryStatus),
        }
    }

    /// Parses a `trailer` keyword, its dictionary, and the `startxref` offset if one follows.
    pub(crate) fn trailer(&mut self) -> Result<Trailer, XrefError> {
        self.parser.read_keyword(TRAILER_KEYWORD)?;
        let dictionary = match self.parser.parse_object()? {
            ObjectVariant::Dictionary(dictionary) => dictionary,
            other => {
                return Err(ObjectReadError::TypeMismatch {
                    expected: ObjectKind::Dictionary,
                    actual: other.kind(),
                }
                .into());
            }
        };
        let offset = self.startxref_offset();

        Ok(Trailer::new(Box::new(dictionary), offset))
    }

    /// Reads the footer after a trailer; `None` when it is absent or malformed.
    ///
    /// A trailer located via `/Prev` may be followed by later body content or another section
    /// instead, which is left unread. The trailer stays usable without its footer.
    fn startxref_offset(&mut self) -> Option<usize> {
        let trailer_end = self.parser.cursor();
        if self.parser.read_keyword(STARTXREF_KEYWORD).is_err() {
            self.parser.seek_cursor(trailer_end);
            return None;
        }
        self.parser.read_number().ok()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use pdf_object_reader::object_id::ObjectId;

    use super::*;

    #[test]
    fn test_parse_valid_xref_section() {
        let data = b"xref\n0 2\n0000000000 65535 f\n0000000017 00000 n\ntrailer\n<< /Size 2 >>\nstartxref\n0\n";
        let mut parser = PdfParser::from(data.as_slice());
        let table = XrefTableParser::new(&mut parser).table().unwrap();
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

        let result = XrefTableParser::new(&mut parser).table();
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_empty_xref_section() {
        let data = b"xref\n0 0\ntrailer\n<< /Size 0 >>\nstartxref\n0\n";
        let mut parser = PdfParser::from(data.as_slice());

        let table = XrefTableParser::new(&mut parser).table().unwrap();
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
        let table = XrefTableParser::new(&mut parser).table().unwrap();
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

        let table = XrefTableParser::new(&mut parser).table().unwrap();

        assert_eq!(table.entries.len(), 3);
        assert!(table.entries[&0].is_free());
        assert_eq!(table.entries[&1].byte_offset(), Some(17));
        assert_eq!(table.entries[&2].byte_offset(), Some(81));
    }

    #[test]
    fn test_parse_old_xref_entry_as_free() {
        let data = b"xref\n1 1\n0000000017 00000 o\ntrailer\n<< /Size 2 >>\nstartxref\n0\n";
        let mut parser = PdfParser::from(data.as_slice());

        let table = XrefTableParser::new(&mut parser).table().unwrap();

        assert!(table.entries[&1].is_free());
    }

    #[test]
    fn test_parse_xref_entry_with_generation_above_u16_as_free() {
        let data = b"xref\n0 2\n0000000006 65536 f \n0000000017 00000 n \ntrailer\n<< /Size 2 >>\n";
        let mut parser = PdfParser::from(data.as_slice());

        let table = XrefTableParser::new(&mut parser).table().unwrap();

        assert!(table.entries[&0].is_free());
        assert_eq!(table.entries[&1].byte_offset(), Some(17));
    }

    #[test]
    fn test_parse_xref_entry_rejects_invalid_status() {
        let data = b"xref\n0 1\n0000000000 65535 x\n";
        let mut parser = PdfParser::from(data.as_slice());

        let error = XrefTableParser::new(&mut parser).table().unwrap_err();

        assert!(matches!(error, XrefError::InvalidEntryStatus('x')));
    }

    #[test]
    fn test_parse_xref_entry_requires_status() {
        let data = b"xref\n0 1\n0000000000 65535";
        let mut parser = PdfParser::from(data.as_slice());

        let error = XrefTableParser::new(&mut parser).table().unwrap_err();

        assert!(matches!(error, XrefError::MissingEntryStatus));
    }

    #[test]
    fn test_parse_subsection_uses_declared_range() {
        let data = b"xref\n4 2\n0000000017 00000 n\n0000000081 00000 n\ntrailer\n<< >>\n";
        let mut parser = PdfParser::from(data.as_slice());
        let table = XrefTableParser::new(&mut parser).table().unwrap();

        assert_eq!(table.entries[&4].byte_offset(), Some(17));
        assert_eq!(table.entries[&5].byte_offset(), Some(81));
    }

    #[test]
    fn test_parse_subsection_handles_leading_free_object_zero() {
        let data = b"xref\n4 3\n0000000000 65535 f\n0000000017 00000 n\n0000000081 00000 n\ntrailer\n<< >>\n";
        let mut parser = PdfParser::from(data.as_slice());
        let table = XrefTableParser::new(&mut parser).table().unwrap();

        assert!(table.entries[&0].is_free());
        assert_eq!(table.entries[&4].byte_offset(), Some(17));
        assert_eq!(table.entries[&5].byte_offset(), Some(81));
    }

    #[test]
    fn test_parse_valid_trailer() {
        let input = b"trailer\n<< /Size 22 /Root 1 0 R >>\nstartxref\n187\n%%EOF";
        let mut parser = PdfParser::from(input.as_slice());

        let trailer = XrefTableParser::new(&mut parser).trailer().unwrap();
        assert_eq!(
            trailer.dictionary.get(b"Root").unwrap(),
            &ObjectVariant::Reference(ObjectId::new(1, 0))
        );
    }

    #[test]
    fn test_parse_trailer_tolerates_spacing_before_startxref() {
        let input = b"trailer\n<< /Size 22 /Root 1 0 R >> \nstartxref\n187\n%%EOF";
        let mut parser = PdfParser::from(input.as_slice());

        let trailer = XrefTableParser::new(&mut parser).trailer().unwrap();
        assert_eq!(
            trailer.dictionary.get(b"Size").unwrap(),
            &ObjectVariant::Integer(22)
        );
        assert_eq!(trailer.offset, Some(187));
    }

    #[test]
    fn test_parse_trailer_tolerates_crlf_and_comments_before_startxref() {
        let input = b"trailer\r\n<< /Size 22 /Root 1 0 R >> %comment\r\nstartxref\r\n187\r\n%%EOF";
        let mut parser = PdfParser::from(input.as_slice());

        let trailer = XrefTableParser::new(&mut parser).trailer().unwrap();
        assert_eq!(
            trailer.dictionary.get(b"Root").unwrap(),
            &ObjectVariant::Reference(ObjectId::new(1, 0))
        );
        assert_eq!(trailer.offset, Some(187));
    }

    #[test]
    fn test_parse_trailer_allows_missing_startxref_for_prev_sections() {
        let input = b"trailer\n<< /Size 22 /Root 1 0 R /Prev 99 >>\nxref\n0 0\n";
        let mut parser = PdfParser::from(input.as_slice());

        let trailer = XrefTableParser::new(&mut parser).trailer().unwrap();
        assert_eq!(
            trailer.dictionary.get(b"Root").unwrap(),
            &ObjectVariant::Reference(ObjectId::new(1, 0))
        );
        assert_eq!(trailer.offset, None);
    }

    #[test]
    fn test_parse_trailer_returns_none_for_invalid_startxref_values() {
        let inputs = [
            b"trailer\n<< /Size 22 /Root 1 0 R >>\nstartxref\n".as_slice(),
            b"trailer\n<< /Size 22 /Root 1 0 R >>\nstartxref\ninvalid".as_slice(),
            b"trailer\n<< /Size 22 /Root 1 0 R >>\nstartxref\n999999999999999999999999999999999999999999999999"
                .as_slice(),
        ];

        for input in inputs {
            let mut parser = PdfParser::from(input);
            let trailer = XrefTableParser::new(&mut parser).trailer().unwrap();

            assert_eq!(trailer.offset, None);
            assert_eq!(
                trailer.dictionary.get(b"Root"),
                Some(&ObjectVariant::Reference(ObjectId::new(1, 0)))
            );
        }
    }

    #[test]
    fn test_parse_trailer_preserves_zero_startxref_value() {
        let input = b"trailer\n<< /Size 1 /Root 1 0 R >>\nstartxref\n0\n%%EOF";
        let mut parser = PdfParser::from(input.as_slice());

        let trailer = XrefTableParser::new(&mut parser).trailer().unwrap();

        assert_eq!(trailer.offset, Some(0));
    }
}
