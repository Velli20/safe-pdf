use std::borrow::Cow;

use pdf_tokenizer::TokenKind;
use thiserror::Error;

use crate::{
    error::{ParserError, unexpected_token},
    parser::PdfParser,
};

/// Represents an error that can occur while parsing a literal string object.
#[derive(Debug, PartialEq, Error)]
pub enum LiteralStringObjectError {
    #[error("Unbalanced parentheses in literal string")]
    UnbalancedParentheses,
}

impl<'a> PdfParser<'a> {
    /// Parses a PDF literal string object from the current position in the input stream.
    ///
    /// A string without escape sequences is borrowed from the input.
    ///
    /// # Errors
    ///
    /// Returns an error if the next token is not a literal string or its parentheses
    /// never balance.
    pub fn parse_literal_string(&mut self) -> Result<Cow<'a, [u8]>, ParserError> {
        match self.lexer.next_token()? {
            Some(token) => match token.kind {
                TokenKind::LiteralString(body) => Ok(literal_string_bytes(body)),
                _ => Err(unexpected_token(Some(token))),
            },
            None => Err(ParserError::UnexpectedEndOfFile),
        }
    }
}

/// Decodes the body of a literal string token, borrowing it when it holds no escape.
pub(crate) fn literal_string_bytes(body: &[u8]) -> Cow<'_, [u8]> {
    if body.contains(&b'\\') {
        Cow::Owned(unescape(body))
    } else {
        Cow::Borrowed(body)
    }
}

/// Resolves the escape sequences of a literal string body (ISO 32000 §7.3.4.2).
///
/// - `\n`, `\r`, `\t`, `\b` and `\f` are control characters, and up to three octal
///   digits are one byte.
/// - `\\`, `\(` and `\)` are the byte after the backslash.
/// - A backslash before an end-of-line marker (LF, CR, or CRLF) continues the string on
///   the next line; both are dropped.
/// - Any other escaped byte keeps its backslash, as the spec permits.
///
/// Line endings written literally in the string are preserved as they are.
fn unescape(body: &[u8]) -> Vec<u8> {
    let mut characters = Vec::with_capacity(body.len());
    let mut bytes = body.iter().copied().peekable();
    while let Some(byte) = bytes.next() {
        if byte != b'\\' {
            characters.push(byte);
            continue;
        }
        let Some(escaped) = bytes.next() else {
            break;
        };
        match escaped {
            b'n' => characters.push(b'\n'),
            b'r' => characters.push(b'\r'),
            b't' => characters.push(b'\t'),
            b'b' => characters.push(0x08),
            b'f' => characters.push(0x0C),
            b'0'..=b'7' => {
                let mut value = u32::from(escaped.saturating_sub(b'0'));
                for _ in 0..2 {
                    let Some(digit) = bytes.next_if(|next| matches!(next, b'0'..=b'7')) else {
                        break;
                    };
                    value = value.saturating_mul(8) | u32::from(digit.saturating_sub(b'0'));
                }
                characters.push(u8::try_from(value & 0xFF).unwrap_or(0));
            }
            b'(' | b')' | b'\\' => characters.push(escaped),
            b'\n' => {}
            b'\r' => {
                let _ = bytes.next_if_eq(&b'\n');
            }
            other => {
                characters.push(b'\\');
                characters.push(other);
            }
        }
    }
    characters
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_literal_string_valid() {
        let valid_inputs: Vec<(&[u8], &[u8])> = vec![
            (b"(Hello, World!)", b"Hello, World!"),
            (b"(This is a test)", b"This is a test"),
            (b"(Nested (parentheses))", b"Nested (parentheses)"),
            (b"(Special characters *!%)", b"Special characters *!%"),
        ];

        for (input, expected) in valid_inputs {
            let mut parser = PdfParser::from(input);

            let result = parser.parse_literal_string().unwrap();
            assert_eq!(result, expected);
        }
    }

    #[test]
    fn test_parse_literal_string_invalid() {
        let invalid_inputs: Vec<&[u8]> = vec![
            b"(Unbalanced parentheses", // Missing closing parenthesis
            b"Unbalanced parentheses)", // Missing opening parenthesis
                                        //b"(Invalid \\ escape)",     // Invalid escape sequence
        ];

        for input in invalid_inputs {
            let mut parser = PdfParser::from(input);
            let result = parser.parse_literal_string();
            assert!(
                result.is_err(),
                "Expected error for invalid input `{}`",
                String::from_utf8_lossy(input)
            );
        }
    }

    #[test]
    fn test_parse_literal_string_with_escapes() {
        let cases: Vec<(&[u8], &[u8])> = vec![
            (b"(Hello World)", b"Hello World"),
            (b"(Line\nBreak)", b"Line\nBreak"),
            (b"(Carriage\rReturn)", b"Carriage\rReturn"),
            (b"(Tab\tSeparated)", b"Tab\tSeparated"),
            (b"(Back\\Slash)", b"Back\\Slash"),
            (b"(Paren\\(\\)Test)", b"Paren()Test"),
        ];

        for (input, expected) in cases {
            let mut parser = PdfParser::from(input);
            let result = parser.parse_literal_string().unwrap();
            assert_eq!(result, expected, "input: {:?}", input);
        }

        // Octal escapes: (\000\035) => bytes [0x00, 0x1D]
        let input: &[u8] = b"(\\000\\035)";
        let mut parser = PdfParser::from(input);
        let result = parser.parse_literal_string().unwrap();
        assert_eq!(result, vec![0x00, 0x1D]);
    }
}
