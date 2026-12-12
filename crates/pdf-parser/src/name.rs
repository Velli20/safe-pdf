use pdf_object_reader::pdf_name::PdfName;
use pdf_tokenizer::TokenKind;
use thiserror::Error;

use crate::{
    error::{ParserError, unexpected_token},
    parser::PdfParser,
};

/// Represents an error that can occur while parsing a Name object.
#[derive(Debug, PartialEq, Error)]
pub enum NameObjectError {
    #[error(
        "Invalid hex escape in name object: Incomplete sequence, expected two hex digits after '#'"
    )]
    IncompleteHexEscape,
    #[error("Invalid hex escape in name object: Non-hex character '{0}' found in sequence")]
    NonHexDigitInEscape(char),
}

impl PdfParser<'_> {
    /// Parses a PDF name object from the current position in the input stream.
    ///
    /// # Returns
    ///
    /// The decoded name (with hex escapes resolved), or an error if the next token is
    /// not a name or holds an invalid escape. A name without escapes is copied straight
    /// from the input.
    pub fn parse_name(&mut self) -> Result<PdfName, ParserError> {
        match self.lexer.next_token()? {
            Some(token) => match token.kind {
                TokenKind::Name(raw) => Ok(decode_name(raw)?),
                _ => Err(unexpected_token(Some(token))),
            },
            None => Err(ParserError::UnexpectedEndOfFile),
        }
    }
}

/// Decodes the raw bytes of a name token, resolving `#xx` escapes.
pub(crate) fn decode_name(raw: &[u8]) -> Result<PdfName, NameObjectError> {
    if raw.contains(&b'#') {
        escape(raw).map(PdfName::from)
    } else {
        Ok(PdfName::from_bytes(raw))
    }
}

/// Decodes escape sequences in PDF name objects.
/// Handles '#' followed by two hex digits by converting them to the corresponding byte value.
fn escape(input: &[u8]) -> Result<Vec<u8>, NameObjectError> {
    let mut result = Vec::with_capacity(input.len());
    let mut iter = input.iter();

    while let Some(&byte) = iter.next() {
        match byte {
            b'#' => {
                let h1 = *iter.next().ok_or(NameObjectError::IncompleteHexEscape)?;
                let h2 = *iter.next().ok_or(NameObjectError::IncompleteHexEscape)?;

                if !h1.is_ascii_hexdigit() {
                    return Err(NameObjectError::NonHexDigitInEscape(char::from(h1)));
                }
                if !h2.is_ascii_hexdigit() {
                    return Err(NameObjectError::NonHexDigitInEscape(char::from(h2)));
                }

                let high = hex_digit_value(h1);
                let low = hex_digit_value(h2);
                result.push((high << 4) | low);
            }
            _ => result.push(byte),
        }
    }
    Ok(result)
}

/// Converts an ASCII hex digit to its numeric value (0–15).
/// Caller must ensure the byte is a valid hex digit.
pub(crate) const fn hex_digit_value(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => b.saturating_sub(b'0'),
        b'a' => 10,
        b'b' => 11,
        b'c' => 12,
        b'd' => 13,
        b'e' => 14,
        b'f' => 15,
        b'A' => 10,
        b'B' => 11,
        b'C' => 12,
        b'D' => 13,
        b'E' => 14,
        b'F' => 15,
        _ => 0,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn test_name_object_valid() {
        let valid_inputs: Vec<(&[u8], &[u8])> = vec![
            (b"/", b""),
            (b"/ ", b""),
            (b"/\n", b""),
            (b"/Name\n", b"Name"),
            (b"/Name\t", b"Name"),
            (b"/Name1 ", b"Name1"),
            (b"/Name ", b"Name"),
            (b"/Name<", b"Name"),
            (b"/Name>", b"Name"),
            (b"/Name[", b"Name"),
            (b"/Name]", b"Name"),
            (b"/Name{", b"Name"),
            (b"/Name}", b"Name"),
            (b"/Name(abc)", b"Name"),
            (b"/Name", b"Name"),
            (b"/A#20Name", b"A Name"),
            (b"/D#23E#5fF", b"D#E_F"),
            (b"/A#20B", b"A B"),
        ];
        for (input, expected) in valid_inputs {
            let mut parser = PdfParser::from(input);
            let value = parser.parse_name().unwrap();
            assert_eq!(
                value.as_bytes(),
                expected,
                "input: `{}`",
                String::from_utf8_lossy(input)
            );
        }
    }

    #[test]
    fn test_name_object_invalid() {
        let invalid_inputs: Vec<&[u8]> = vec![
            b"Name",     // Missing leading '/'
            b"/Name#",   // '#' at the end, no hex digits
            b"/Name#2",  // Only one hex digit after '#'
            b"/Name#ZZ", // Invalid hex digits after '#'
            //b"/Name\0WithNull", // Null byte in name
            b"/#",       // '#' without hex digits
            b"/##",      // Double '#' with no valid escapes
            b"/Name#G1", // 'G' is not a valid hex digit
        ];
        for input in invalid_inputs {
            let mut parser = PdfParser::from(input);
            let result = parser.parse_name();
            if result.is_ok() {
                panic!(
                    "Expected error for input `{}`",
                    String::from_utf8_lossy(input)
                );
            }
            assert!(result.is_err());
        }
    }
}
