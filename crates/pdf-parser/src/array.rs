use pdf_object_reader::pdf_array::PdfArray;
use pdf_tokenizer::TokenKind;

use crate::{error::ParserError, parser::PdfParser};

impl PdfParser<'_> {
    /// Parses a PDF array object from the current position in the input stream.
    ///
    /// # Returns
    ///
    /// An `Array` object containing the parsed PDF objects as its elements,
    /// or a `ParserError` if the input is malformed (e.g., missing delimiters,
    /// invalid object syntax within the array, or an unexpected token).
    ///
    /// An array that is still open when its enclosing dictionary's `>>` arrives ends
    /// there, leaving `>>` to close the dictionary.
    pub fn parse_array(&mut self) -> Result<PdfArray, ParserError> {
        self.expect(TokenKind::ArrayOpen)?;
        self.array_after_open()
    }

    /// Parses the elements of an array whose `[` has been read, through its `]`.
    pub(crate) fn array_after_open(&mut self) -> Result<PdfArray, ParserError> {
        let mut values = Vec::new();
        loop {
            match self.lexer.peek_token()?.map(|token| token.kind) {
                Some(TokenKind::ArrayClose) => {
                    let _ = self.lexer.next_token()?;
                    return Ok(PdfArray::from(values));
                }
                Some(TokenKind::DictionaryClose) => return Ok(PdfArray::from(values)),
                Some(_) => values.push(self.parse_object()?),
                None => return Err(ParserError::UnexpectedEndOfFile),
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {

    use super::*;

    #[test]
    fn test_parse_array_valid() {
        let valid_inputs: Vec<(&[u8], usize)> = vec![
            (b"[]", 0),
            (b"[ ]", 0),
            (b"[\n]", 0),
            (b"[1 2 3]", 3),
            (b"[ 4 0 R]", 1),
            (b"[true false null]", 3),
            (b"[<4E6F762073686D6F7A206B6120706F702E> /Name]", 2),
            (b"[1.5 -2.3 0]", 3),
            (b"[<< /Key /Value >> (String)]", 2),
        ];

        for (input, expected_count) in valid_inputs {
            let mut parser = PdfParser::from(input);
            let result = parser.parse_array().unwrap();
            assert_eq!(
                result.len(),
                expected_count,
                "Expected {} elements, got {}",
                expected_count,
                result.len()
            );
        }

        let mut parser = PdfParser::from(b"[]0".as_slice());
        let result = parser.parse_array().unwrap();
        assert!(result.is_empty());
        assert_eq!(parser.peek_byte(), Some(b'0'));
    }

    #[test]
    fn test_parse_array_invalid() {
        let invalid_inputs: Vec<&[u8]> = vec![
            b"[1 2 3",              // Missing closing ']'
            b"1 2 3]",              // Missing opening '['
            b"[1 2 invalid_token]", // Invalid token inside array
        ];

        for input in invalid_inputs {
            let mut parser = PdfParser::from(input);
            if let Ok(v) = parser.parse_array() {
                panic!(
                    "Expected Err, got {:?} len {} input '{}™",
                    v,
                    v.len(),
                    String::from_utf8_lossy(input)
                );
            }
        }
    }
}
