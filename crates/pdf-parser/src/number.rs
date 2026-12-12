use pdf_object_reader::object_variant::ObjectVariant;
use pdf_tokenizer::TokenKind;

use crate::{error::ParserError, parser::PdfParser};

impl PdfParser<'_> {
    /// Parses a PDF numeric object (integer or real) from the current position in the input stream.
    ///
    /// # Returns
    ///
    /// A `Number` object containing the parsed integer (`i64`) or real (`f64`) value,
    /// or a `ParserError` on failure. The lexer's number rules apply: a lexeme stops at
    /// the first byte that cannot continue it, an integer outside the `i64` range is a
    /// real, and a lone sign before another token is zero.
    pub fn parse_number(&mut self) -> Result<ObjectVariant, ParserError> {
        match self.lexer.next_token()? {
            Some(token) => match token.kind {
                TokenKind::Integer(value) => Ok(ObjectVariant::Integer(value)),
                TokenKind::Real(value) => Ok(ObjectVariant::Real(value)),
                _ => Err(ParserError::UnexpectedTokenAt {
                    token: String::from_utf8_lossy(token.lexeme.get(..1).unwrap_or_default())
                        .into_owned(),
                    position: token.start,
                }),
            },
            None => Err(ParserError::UnexpectedEndOfFile),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_number_valid_integers() {
        let valid_inputs: Vec<(&[u8], i64)> = vec![
            (b"123 ", 123),
            (b"-456 ", -456),
            (b"+789 ", 789),
            (b"0 ", 0),
            (b"2147483647 ", 2147483647),
            (b"-2147483647 ", -2147483647),
        ];

        for (input, expected) in valid_inputs {
            let mut parser = PdfParser::from(input);
            let result = parser.parse_number().unwrap();
            assert_eq!(result, ObjectVariant::Integer(expected));
        }
    }

    #[test]
    fn test_parse_number_valid_floats() {
        let valid_inputs: Vec<(&[u8], f64)> = vec![
            (b"123.456 ", 123.456),
            (b"-0.789 ", -0.789),
            #[allow(clippy::approx_constant)]
            (b"+3.14 ", 3.14),
            (b"0.0 ", 0.0),
            (b".00048828125", 0.00048828125),
            (b"-.00048828125", -0.00048828125),
            // "0." is a valid PDF real number representing 0.0
            (b"0.", 0.0),
            (b"+0.", 0.0),
            (b"-0.", -0.0),
            (b"42.", 42.0),
        ];

        for (input, expected) in valid_inputs {
            let mut parser = PdfParser::from(input);
            let result = parser.parse_number().unwrap();
            assert_eq!(result, ObjectVariant::Real(expected));
        }
    }

    #[test]
    fn test_parse_number_invalid() {
        let invalid_inputs: Vec<&[u8]> = vec![
            b"--42", // double minus
            b"++17", // double plus
            b"+-5",  // invalid combination
            b".", b"-.",
        ];

        for input in invalid_inputs {
            let mut parser = PdfParser::from(input);
            let result = parser.parse_number();
            assert!(
                result.is_err(),
                "Expected error for invalid input `{}`",
                String::from_utf8_lossy(input)
            );
        }
    }

    #[test]
    fn test_parse_number_treats_bare_sign_as_zero_and_keeps_next_token() {
        for (input, trailing) in [
            (b"-(".as_slice(), b"(".as_slice()),
            (b"+(".as_slice(), b"(".as_slice()),
        ] {
            let mut parser = PdfParser::from(input);

            let result = parser.parse_number().unwrap();

            assert_eq!(result, ObjectVariant::Integer(0));
            assert_eq!(parser.remaining_input(), trailing);
        }
    }

    #[test]
    fn test_parse_number_keeps_trailing_bytes_for_best_effort() {
        let mut parser = PdfParser::from(b"61endobj".as_slice());

        let result = parser.parse_number().unwrap();

        assert_eq!(result, ObjectVariant::Integer(61));
        assert_eq!(parser.remaining_input(), b"endobj");
    }

    #[test]
    fn test_parse_number_integer_boundaries_and_overflow_positions() {
        for (input, expected) in [
            (b"9223372036854775807".as_slice(), i64::MAX),
            (b"-9223372036854775807".as_slice(), -i64::MAX),
            (b"-9223372036854775808".as_slice(), i64::MIN),
        ] {
            let mut parser = PdfParser::from(input);

            assert_eq!(
                parser.parse_number().unwrap(),
                ObjectVariant::Integer(expected)
            );
            assert_eq!(parser.position(), input.len());
        }

        let max_half = format!("{:.0}", f64::MAX / 2.0);
        let min_half = format!("-{max_half}");
        for input in [
            b"9223372036854775808".as_slice(),
            b"-9223372036854775809".as_slice(),
            max_half.as_bytes(),
            min_half.as_bytes(),
        ] {
            let mut parser = PdfParser::from(input);
            let expected = std::str::from_utf8(input).unwrap().parse::<f64>().unwrap();

            assert_eq!(
                parser.parse_number().unwrap(),
                ObjectVariant::Real(expected)
            );
            assert_eq!(parser.position(), input.len());
        }

        let too_long = format!("{:.0}0", f64::MAX);
        let mut parser = PdfParser::from(too_long.as_bytes());
        assert_eq!(
            parser.parse_number().unwrap_err(),
            ParserError::InvalidNumber(too_long.clone())
        );
    }

    #[test]
    fn test_parse_number_uses_standard_real_bit_patterns() {
        let expected = "12.12345678901234567890".parse::<f64>().unwrap();
        let mut parser = PdfParser::from(b"12.12345678901234567890".as_slice());

        let ObjectVariant::Real(actual) = parser.parse_number().unwrap() else {
            panic!("expected a real number");
        };

        assert_eq!(actual.to_bits(), expected.to_bits());

        let mut negative_zero_parser = PdfParser::from(b"-0.".as_slice());
        let ObjectVariant::Real(negative_zero) = negative_zero_parser.parse_number().unwrap()
        else {
            panic!("expected a real number");
        };
        assert_eq!(negative_zero.to_bits(), (-0.0_f64).to_bits());
    }

    #[test]
    fn test_parse_number_reports_invalid_lexeme_and_preserves_cursor_positions() {
        let mut invalid = PdfParser::from(b"--42".as_slice());
        assert_eq!(
            invalid.parse_number().unwrap_err(),
            ParserError::InvalidNumber("-".to_owned())
        );
        assert_eq!(invalid.position(), 1);

        let mut whitespace = PdfParser::from(b"1\0\t\n\x0c\r 2".as_slice());
        assert_eq!(
            whitespace.parse_number().unwrap(),
            ObjectVariant::Integer(1)
        );
        assert_eq!(whitespace.remaining_input(), b"\0\t\n\x0c\r 2");
    }
}
