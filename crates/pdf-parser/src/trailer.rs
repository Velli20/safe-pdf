use crate::{error::ParserError, parser::PdfParser};
use pdf_object_reader::{
    object_error::ObjectError, object_kind::ObjectKind, object_variant::ObjectVariant,
    trailer::Trailer,
};

impl PdfParser<'_> {
    /// Parses the PDF file trailer from the current position in the input stream.
    ///
    /// # Returns
    ///
    /// A `Trailer` object containing the parsed dictionary or a `ParserError`
    /// if the trailer is malformed.
    pub fn parse_trailer(&mut self) -> Result<Trailer, ParserError> {
        const TRAILER_KEYWORD: &[u8] = b"trailer";
        const START_XREF_KEYWORD: &[u8] = b"startxref";

        // Expect the `trailer` keyword.
        self.read_keyword(TRAILER_KEYWORD)?;

        // Try parse dictionary object.
        let dictionary = self.parse_object()?;

        let dictionary = match dictionary {
            ObjectVariant::Dictionary(value) => value,
            other => {
                return Err(ObjectError::TypeMismatch {
                    expected: ObjectKind::Dictionary,
                    actual: other.kind(),
                }
                .into());
            }
        };

        // A trailer located via /Prev may be followed by later body content or another xref
        // section rather than an immediate startxref footer. Preserve a usable startxref
        // offset when present, but retain the trailer dictionary when its footer is absent
        // or malformed so callers can recover the cross-reference data independently.
        let starts_footer = matches!(
            self.lexer.peek_token(),
            Some(token) if token.is_keyword(START_XREF_KEYWORD)
        );
        let offset = if starts_footer {
            let _ = self.lexer.next_token();
            self.read_number::<usize>().ok()
        } else {
            None
        };

        Ok(Trailer::new(Box::new(dictionary), offset))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use pdf_object_reader::object_variant::ObjectVariant;

    use super::*;

    #[test]
    fn test_parse_valid_trailer() {
        let input = b"trailer\n<< /Size 22 /Root 1 0 R >>\nstartxref\n187\n%%EOF";
        let mut parser = PdfParser::from(input.as_slice());

        let trailer = parser.parse_trailer().unwrap();
        assert_eq!(
            trailer.dictionary.get(b"Root").unwrap(),
            &ObjectVariant::Reference(pdf_object_reader::object_id::ObjectId::new(1, 0))
        );
    }

    #[test]
    fn test_parse_trailer_tolerates_spacing_before_startxref() {
        let input = b"trailer\n<< /Size 22 /Root 1 0 R >> \nstartxref\n187\n%%EOF";
        let mut parser = PdfParser::from(input.as_slice());

        let trailer = parser.parse_trailer().unwrap();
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

        let trailer = parser.parse_trailer().unwrap();
        assert_eq!(
            trailer.dictionary.get(b"Root").unwrap(),
            &ObjectVariant::Reference(pdf_object_reader::object_id::ObjectId::new(1, 0))
        );
        assert_eq!(trailer.offset, Some(187));
    }

    #[test]
    fn test_parse_trailer_allows_missing_startxref_for_prev_sections() {
        let input = b"trailer\n<< /Size 22 /Root 1 0 R /Prev 99 >>\nxref\n0 0\n";
        let mut parser = PdfParser::from(input.as_slice());

        let trailer = parser.parse_trailer().unwrap();
        assert_eq!(
            trailer.dictionary.get(b"Root").unwrap(),
            &ObjectVariant::Reference(pdf_object_reader::object_id::ObjectId::new(1, 0))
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
            let trailer = parser.parse_trailer().unwrap();

            assert_eq!(trailer.offset, None);
            assert_eq!(
                trailer.dictionary.get(b"Root"),
                Some(&ObjectVariant::Reference(
                    pdf_object_reader::object_id::ObjectId::new(1, 0)
                ))
            );
        }
    }

    #[test]
    fn test_parse_trailer_preserves_zero_startxref_value() {
        let input = b"trailer\n<< /Size 1 /Root 1 0 R >>\nstartxref\n0\n%%EOF";
        let mut parser = PdfParser::from(input.as_slice());

        let trailer = parser.parse_trailer().unwrap();

        assert_eq!(trailer.offset, Some(0));
    }
}
