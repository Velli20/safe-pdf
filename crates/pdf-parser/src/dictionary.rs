use pdf_object_reader::{
    dictionary::Dictionary, object_variant::ObjectVariant, pdf_name::PdfName,
    pdf_string::PdfString, string_kind::StringKind,
};
use pdf_tokenizer::{TokenKind, character_class::is_pdf_regular_character};

use crate::{error::ParserError, parser::PdfParser};

enum DictionaryEntryState {
    ExpectKeyOrTerminator,
    ExpectValue { key: PdfName },
    ContinueNameValue { key: PdfName, value: PdfName },
}

impl PdfParser<'_> {
    /// Parses a PDF dictionary object from the current position in the input stream.
    ///
    /// # Returns
    ///
    /// A `Dictionary` object containing the parsed key-value pairs,
    /// or a `ParserError` if the input is malformed.
    pub fn parse_dictionary(&mut self) -> Result<Dictionary, ParserError> {
        self.expect(TokenKind::DictionaryOpen)?;
        self.dictionary_after_open()
    }

    /// Parses the entries of a dictionary whose `<<` has been read, through its `>>`.
    pub(crate) fn dictionary_after_open(&mut self) -> Result<Dictionary, ParserError> {
        let dictionary = self.parse_dictionary_entries()?;

        // Consume the closing `>>` of the dictionary. A dictionary that runs into its
        // object's `endobj` is closed there, leaving the keyword to the object parser.
        if !self.is_at_endobj() {
            self.expect(TokenKind::DictionaryClose)?;
        }

        Ok(dictionary)
    }

    /// Parses the key-value pairs inside a regular dictionary until `>>` or `endobj`.
    fn parse_dictionary_entries(&mut self) -> Result<Dictionary, ParserError> {
        let mut dictionary = Dictionary::default();
        let mut state = DictionaryEntryState::ExpectKeyOrTerminator;

        loop {
            // A token that fails to lex is left to the state step: regular characters
            // such as `--x` form no valid token, but can still continue a spaced name.
            if matches!(self.lexer.peek_token(), Ok(None)) {
                return Err(ParserError::UnexpectedEndOfFile);
            }

            if matches!(state, DictionaryEntryState::ExpectKeyOrTerminator)
                && self.is_at_dictionary_end()
            {
                return Ok(dictionary);
            }

            state = self.next_dictionary_state(&mut dictionary, state)?;
        }
    }

    /// Parses the inline-image dictionary that precedes `ID`.
    ///
    /// This stops as soon as the next token is no longer a name key, leaving `ID` in
    /// the input stream for the caller to consume.
    pub(crate) fn parse_inline_image_entries(&mut self) -> Result<Dictionary, ParserError> {
        let mut dictionary = Dictionary::default();

        loop {
            match self.lexer.peek_token() {
                Ok(Some(token)) if matches!(token.kind, TokenKind::Name(_)) => {}
                Ok(None) => return Err(ParserError::UnexpectedEndOfFile),
                _ => return Ok(dictionary),
            }

            let key = self.parse_name()?;
            let object = self.parse_inline_image_dictionary_value()?;
            dictionary.insert(key, object);
        }
    }

    /// Parses a single inline-image dictionary value.
    ///
    /// Inline-image dictionaries allow bare names as values, so this preserves
    /// the leading slash form when the next token is another name.
    fn parse_inline_image_dictionary_value(&mut self) -> Result<ObjectVariant, ParserError> {
        if self.next_is_name() {
            Ok(PdfString::from(self.parse_name()?, StringKind::Name))
        } else {
            self.parse_object()
        }
    }

    /// Advances the regular dictionary state machine by one step.
    fn next_dictionary_state(
        &mut self,
        dictionary: &mut Dictionary,
        state: DictionaryEntryState,
    ) -> Result<DictionaryEntryState, ParserError> {
        match state {
            DictionaryEntryState::ExpectKeyOrTerminator => self.parse_dictionary_key_state(),
            DictionaryEntryState::ExpectValue { key } => {
                self.parse_dictionary_value_state(dictionary, key)
            }
            DictionaryEntryState::ContinueNameValue { key, value } => {
                self.continue_dictionary_name_value(dictionary, key, value)
            }
        }
    }

    /// Reads the next dictionary key and transitions to value parsing.
    fn parse_dictionary_key_state(&mut self) -> Result<DictionaryEntryState, ParserError> {
        let key = self.parse_name()?;
        Ok(DictionaryEntryState::ExpectValue { key })
    }

    /// Parses the next value for a regular dictionary entry.
    ///
    /// If the value starts with `/`, the parser keeps consuming adjacent regular
    /// characters so spaced name values remain intact.
    fn parse_dictionary_value_state(
        &mut self,
        dictionary: &mut Dictionary,
        key: PdfName,
    ) -> Result<DictionaryEntryState, ParserError> {
        if self.next_is_name() {
            let value = self.parse_name()?;
            return Ok(DictionaryEntryState::ContinueNameValue { key, value });
        }

        let object = self.parse_object()?;
        dictionary.insert(key, object);
        Ok(DictionaryEntryState::ExpectKeyOrTerminator)
    }

    /// Extends a spaced name value until it reaches a real delimiter or key boundary.
    ///
    /// Recovery for malformed names such as `/Font Name`: the run of regular characters
    /// after the name is read as raw bytes, whatever tokens it would lex as.
    fn continue_dictionary_name_value(
        &mut self,
        dictionary: &mut Dictionary,
        key: PdfName,
        value: PdfName,
    ) -> Result<DictionaryEntryState, ParserError> {
        self.lexer.skip_trivia();
        let Some(byte) = self.lexer.peek_byte() else {
            return Err(ParserError::UnexpectedEndOfFile);
        };

        if !is_pdf_regular_character(byte) || self.is_at_endobj() {
            dictionary.insert(key, PdfString::from(value, StringKind::Name));
            return Ok(DictionaryEntryState::ExpectKeyOrTerminator);
        }

        let suffix = self.lexer.read_while(is_pdf_regular_character);
        let value = PdfName::from([value.as_bytes(), suffix].join(&b' '));

        Ok(DictionaryEntryState::ContinueNameValue { key, value })
    }

    /// Returns whether the next token is a name.
    fn next_is_name(&mut self) -> bool {
        matches!(
            self.lexer.peek_token(),
            Ok(Some(token)) if matches!(token.kind, TokenKind::Name(_))
        )
    }

    /// Returns `true` when the next token closes the current dictionary: `>>`, or the
    /// `endobj` of an object whose dictionary was never closed.
    fn is_at_dictionary_end(&mut self) -> bool {
        matches!(
            self.lexer.peek_token(),
            Ok(Some(token)) if token.kind == TokenKind::DictionaryClose
        ) || self.is_at_endobj()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {

    use super::*;

    #[test]
    fn test_dictionary_valid() {
        let inputs: Vec<(&[u8], usize)> = vec![
            (b"<< >>", 0),
            (b"<< /Type /Catalog >>", 1),
            (b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>", 3),
            (
                b"<< /Type /Annot /Rect [100 100 200 200] /A << /S /URI /URI (https://example.com) >> >>",
                3,
            ),
            (b"<< /Author (John Doe) /IsDraft true >>", 2),
            (b"<< /Count 42 /ID <4FAE23> >>", 2),
        ];

        for (input, expected_count) in inputs {
            let mut parser = PdfParser::from(input);
            let result = parser.parse_dictionary().unwrap();

            assert_eq!(
                result.len(),
                expected_count,
                "Expected {} elements for input '{}', got {}",
                expected_count,
                String::from_utf8_lossy(input),
                result.len()
            );
        }
    }

    #[test]
    fn test_dictionary_recovers_spaced_name_value() {
        let mut parser = PdfParser::from(b"<< /AnyName /A B /Next 1 >>".as_slice());
        let result = parser.parse_dictionary().unwrap();

        assert_eq!(
            result.get(b"AnyName"),
            Some(&pdf_object_reader::pdf_string::PdfString::from(
                b"A B",
                pdf_object_reader::string_kind::StringKind::Name
            ))
        );
        assert_eq!(result.get(b"Next"), Some(&ObjectVariant::Integer(1)));
    }

    #[test]
    fn test_dictionary_recovers_multiple_spaced_name_tokens() {
        let mut parser = PdfParser::from(b"<< /AnyName /A B C /Next 1 >>".as_slice());
        let result = parser.parse_dictionary().unwrap();

        assert_eq!(
            result.get(b"AnyName"),
            Some(&pdf_object_reader::pdf_string::PdfString::from(
                b"A B C",
                pdf_object_reader::string_kind::StringKind::Name
            ))
        );
        assert_eq!(result.get(b"Next"), Some(&ObjectVariant::Integer(1)));
    }

    #[test]
    fn test_dictionary_spaced_name_recovery_stops_at_next_key() {
        let mut parser = PdfParser::from(b"<< /Name /Value /Next /Other >>".as_slice());
        let result = parser.parse_dictionary().unwrap();

        assert_eq!(
            result.get(b"Name"),
            Some(&pdf_object_reader::pdf_string::PdfString::from(
                b"Value",
                pdf_object_reader::string_kind::StringKind::Name
            ))
        );
        assert_eq!(
            result.get(b"Next"),
            Some(&pdf_object_reader::pdf_string::PdfString::from(
                b"Other",
                pdf_object_reader::string_kind::StringKind::Name
            ))
        );
    }

    #[test]
    fn dictionary_preserves_non_utf8_name_keys_and_values() {
        let mut parser = PdfParser::from(b"<< /#FF /#FE >>".as_slice());
        let result = parser
            .parse_dictionary()
            .expect("arbitrary Name bytes should parse");

        assert_eq!(
            result.get(&[0xFF]),
            Some(&pdf_object_reader::pdf_string::PdfString::from(
                vec![0xFE],
                pdf_object_reader::string_kind::StringKind::Name
            ))
        );
    }

    #[test]
    fn test_dictionary_rejects_bare_regular_token_after_non_name_value() {
        let mut parser = PdfParser::from(b"<< /Count 1 Foo /Next 2 >>".as_slice());
        let result = parser.parse_dictionary();

        assert!(result.is_err());
    }

    #[test]
    fn test_dictionary_invalid() {
        let inputs: Vec<&[u8]> = vec![
            // Missing closing >>
            b"<< /Type /Page",
            // No leading <<
            b"/Type /Page >>",
            // Invalid key format
            b"<< Type /Page >>",
            // Non-name as key
            b"<< (Title) /Something >>",
            // Unterminated string
            b"<< /Title (Missing end >>",
            // Unexpected object inside dictionary
            b"<< /Stream stream... endstream >>",
            // Invalid hex string
            b"<< /ID <Z23G> >>",
        ];

        for input in inputs {
            let mut parser = PdfParser::from(input);
            let result = parser.parse_dictionary();

            assert!(
                result.is_err(),
                "Expected Err for input '{}', got {:?}",
                String::from_utf8_lossy(input),
                result
            );
        }
    }

    #[test]
    fn test_inline_image_dictionary_stops_before_data_keyword() {
        let mut parser = PdfParser::from(b"/IM true /W 1 /H 1 ID \x00\x01".as_slice());
        let result = parser.parse_inline_image_entries().unwrap();

        assert_eq!(result.len(), 3);
        assert!(parser.remaining_input().starts_with(b" ID \x00\x01"));
    }

    #[test]
    fn test_inline_image_dictionary_name_value_stops_before_data_keyword() {
        let mut parser = PdfParser::from(b"/CS /DeviceGray ID \x00\x01".as_slice());
        let result = parser.parse_inline_image_entries().unwrap();

        assert_eq!(
            result.get(b"CS"),
            Some(&pdf_object_reader::pdf_string::PdfString::from(
                b"DeviceGray",
                pdf_object_reader::string_kind::StringKind::Name
            ))
        );
        assert!(parser.remaining_input().starts_with(b" ID \x00\x01"));
    }

    #[test]
    fn test_inline_image_dictionary_missing_value_errors() {
        let mut parser = PdfParser::from(b"/Title ID".as_slice());
        let result = parser.parse_inline_image_entries();

        assert!(result.is_err());
    }
}
