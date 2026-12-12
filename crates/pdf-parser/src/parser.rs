use crate::{
    error::{ParserError, unexpected_token},
    hex_string::hex_string_bytes,
    literal_string::literal_string_bytes,
    name::decode_name,
};
use pdf_object_reader::{
    object_variant::ObjectVariant, pdf_string::PdfString, string_kind::StringKind,
};
use pdf_tokenizer::{
    Cursor, Lexer, Segments, Token, TokenKind, TriviaMode,
    character_class::{is_pdf_delimiter, is_pdf_regular_character, is_pdf_whitespace},
};

/// Parses PDF objects from a borrowed byte slice.
pub struct PdfParser<'a> {
    /// The lexer that reads tokens, and raw bytes inside data regions.
    pub(crate) lexer: Lexer<'a>,
    /// Tracks the current recursive nesting depth while parsing.
    ///
    /// The parser increments this on entry to each object and decrements on exit.
    current_nesting_depth: usize,
}

impl<'a> From<&'a [u8]> for PdfParser<'a> {
    /// Creates a parser for the file structure, where `%%EOF` is a marker.
    fn from(input: &'a [u8]) -> Self {
        PdfParser {
            lexer: Lexer::new(input, TriviaMode::KeepEofMarker),
            current_nesting_depth: 0,
        }
    }
}

impl<'a> From<&'a Segments<'a>> for PdfParser<'a> {
    /// Creates a parser that reads `segments` in order as one input, in which the end of
    /// each segment ends a token, such as the streams of a content stream array.
    fn from(segments: &'a Segments<'a>) -> Self {
        PdfParser {
            lexer: Lexer::from_segments(segments, TriviaMode::KeepEofMarker),
            current_nesting_depth: 0,
        }
    }
}

impl<'a> PdfParser<'a> {
    /// Maximum nesting depth for PDF objects.
    const MAX_NESTING_DEPTH: usize = 32;

    /// Creates an independent parser positioned at an absolute byte offset.
    ///
    /// The returned parser borrows the same input, starts with a fresh nesting
    /// depth, and does not share cursor state with this parser.
    pub fn at_offset(&self, offset: usize) -> Result<Self, ParserError> {
        let input = self.lexer.input();
        if offset > input.len() {
            return Err(ParserError::InvalidOffset {
                offset,
                input_length: input.len(),
            });
        }

        let mut lexer = Lexer::new(input, self.lexer.mode());
        lexer.seek(offset);
        Ok(Self {
            lexer,
            current_nesting_depth: 0,
        })
    }

    /// Returns the current absolute byte offset, within the current segment when the
    /// parser reads several.
    ///
    /// After a token is read this is the end of that token, before any whitespace or
    /// comment that follows it.
    pub fn position(&self) -> usize {
        self.lexer.position()
    }

    /// Returns the current position, with the segment it is in.
    pub fn cursor(&self) -> Cursor {
        self.lexer.cursor()
    }

    /// Moves to `cursor`, which may be in an earlier or later segment.
    pub fn seek_cursor(&mut self, cursor: Cursor) {
        self.lexer.seek_cursor(cursor);
    }

    /// Returns the unconsumed input of the current segment, beginning at the cursor.
    pub fn remaining_input(&self) -> &'a [u8] {
        self.lexer.remaining()
    }

    /// Returns the next raw byte without consuming it.
    pub fn peek_byte(&self) -> Option<u8> {
        self.lexer.peek_byte()
    }

    /// Consumes and returns the next raw byte.
    pub fn read_byte(&mut self) -> Option<u8> {
        self.lexer.next_byte()
    }

    /// Returns the complete input this parser reads, or the current segment when it
    /// reads several, independent of its cursor.
    pub fn input(&self) -> &'a [u8] {
        self.lexer.input()
    }

    /// Returns whether the next token is a number written with a leading digit.
    pub fn next_is_number(&mut self) -> bool {
        matches!(self.lexer.peek_token(), Some(token) if token.starts_with_digit())
    }

    /// Returns whether an absolute input position can begin a PDF token.
    ///
    /// The beginning of the file is always a token boundary. Every later position is
    /// a boundary only when the preceding byte is PDF whitespace or a delimiter.
    /// Callers must separately verify that a token actually begins at `position`.
    pub fn is_token_start_at(&self, position: usize) -> bool {
        position == 0
            || position
                .checked_sub(1)
                .and_then(|index| self.lexer.input().get(index))
                .is_some_and(|byte| is_pdf_delimiter(*byte))
    }

    /// Advances past any whitespace characters at the current position.
    pub fn skip_whitespace(&mut self) {
        let _ = self.lexer.read_while(is_pdf_whitespace);
    }

    /// Skips whitespace and comments, stopping at a `%%EOF` marker.
    ///
    /// For code that reads raw bytes at a token boundary; token reads skip trivia
    /// themselves. Embedded grammars, where `%%EOF` is ordinary comment text, use
    /// [`Self::skip_whitespace_and_all_comments`].
    pub fn skip_whitespace_and_comments(&mut self) {
        self.lexer.skip_trivia_with(TriviaMode::KeepEofMarker);
    }

    /// Skips whitespace and comments, treating `%%EOF` as an ordinary comment.
    ///
    /// For grammars where `%%EOF` carries no file-structure meaning, such as content
    /// streams and CMaps, or scans that treat earlier revisions' markers as separators.
    pub fn skip_whitespace_and_all_comments(&mut self) {
        self.lexer.skip_trivia_with(TriviaMode::EofMarkerIsComment);
    }

    /// Reads a PDF operator name from the current parser position.
    ///
    /// Content stream operators are PDF keywords, so this reads a single token
    /// consisting of consecutive regular PDF characters.
    pub fn read_operator_name(&mut self) -> Result<&'a [u8], ParserError> {
        match self.lexer.peek_byte() {
            Some(byte) if is_pdf_regular_character(byte) => {
                Ok(self.lexer.read_while(is_pdf_regular_character))
            }
            Some(byte) => Err(ParserError::InvalidToken(char::from(byte))),
            None => Err(ParserError::UnexpectedEndOfFile),
        }
    }

    /// Reads an integer written with digits only and converts it to `T`.
    ///
    /// Object numbers, generations, and cross-reference fields are written this way.
    /// Lexing stops at the first byte that cannot continue the number, so `123abc`
    /// reads `123` and leaves `abc`.
    pub fn read_number<T: TryFrom<i64>>(&mut self) -> Result<T, ParserError> {
        match self.lexer.next_token() {
            Some(token) => token.unsigned().ok_or_else(|| match token.kind {
                TokenKind::Integer(_) | TokenKind::Real(_) | TokenKind::InvalidNumber => {
                    ParserError::InvalidNumber(String::from_utf8_lossy(token.lexeme).into_owned())
                }
                _ => ParserError::UnexpectedTokenAt {
                    token: String::from_utf8_lossy(token.lexeme.get(..1).unwrap_or_default())
                        .into_owned(),
                    position: token.start,
                },
            }),
            None => Err(ParserError::UnexpectedEndOfFile),
        }
    }

    /// Reads the keyword `keyword` as the next token.
    ///
    /// # Errors
    ///
    /// Returns an error if the next token is another keyword, including one that only
    /// begins with `keyword` (no delimiter follows it), or not a keyword at all.
    pub fn read_keyword(&mut self, keyword: &[u8]) -> Result<(), ParserError> {
        match self.lexer.next_token() {
            Some(token) if token.is_keyword(keyword) => Ok(()),
            Some(Token {
                kind: TokenKind::Keyword(found),
                start,
                ..
            }) => Err(
                match found.strip_prefix(keyword).and_then(|rest| rest.first()) {
                    Some(&next) => ParserError::MissingDelimiterAfterKeyword {
                        keyword: String::from_utf8_lossy(keyword).into_owned(),
                        found: next,
                        position: start.saturating_add(keyword.len()),
                    },
                    None => ParserError::InvalidKeyword(
                        String::from_utf8_lossy(keyword).into_owned(),
                        String::from_utf8_lossy(found).into_owned(),
                    ),
                },
            ),
            Some(token) => Err(ParserError::InvalidToken(char::from(
                token.lexeme.first().copied().unwrap_or_default(),
            ))),
            None => Err(ParserError::UnexpectedEndOfFile),
        }
    }

    /// Reads the keyword `keyword`, which must begin exactly at the cursor.
    ///
    /// For keywords that follow raw data, such as `endstream` and `EI`: no trivia may
    /// come first, and only a regular-character token is ever lexed, so a probe inside
    /// binary data never scans an unbounded string.
    pub(crate) fn read_adjacent_keyword(&mut self, keyword: &[u8]) -> Result<(), ParserError> {
        match self.lexer.peek_byte() {
            Some(byte) if is_pdf_regular_character(byte) => self.read_keyword(keyword),
            Some(byte) => Err(ParserError::InvalidToken(char::from(byte))),
            None => Err(ParserError::UnexpectedEndOfFile),
        }
    }

    /// Consumes the next token, which must be of kind `kind`.
    pub(crate) fn expect(&mut self, kind: TokenKind<'_>) -> Result<(), ParserError> {
        match self.lexer.next_token() {
            Some(token) if token.kind == kind => Ok(()),
            token => Err(unexpected_token(token)),
        }
    }

    fn parse_object_internal(&mut self) -> Result<ObjectVariant, ParserError> {
        match self.lexer.next_token() {
            Some(token) => self.object_from_token(token),
            None => Ok(ObjectVariant::EndOfFile),
        }
    }

    /// Builds the object that `token` begins, reading the rest of it when it is compound.
    fn object_from_token(&mut self, token: Token<'a>) -> Result<ObjectVariant, ParserError> {
        Ok(match token.kind {
            TokenKind::EofMarker => ObjectVariant::EndOfFile,
            TokenKind::Keyword(_) => self.keyword_object(token)?,
            TokenKind::DictionaryOpen => ObjectVariant::Dictionary(self.dictionary_after_open()?),
            TokenKind::ArrayOpen => ObjectVariant::Array(self.array_after_open()?),
            TokenKind::HexString(body) => ObjectVariant::String(PdfString {
                bytes: hex_string_bytes(body)?,
                kind: StringKind::Hexadecimal,
            }),
            TokenKind::LiteralString(body) => {
                PdfString::from(literal_string_bytes(body), StringKind::Literal)
            }
            TokenKind::Name(raw) => ObjectVariant::String(PdfString {
                bytes: decode_name(raw)?.into(),
                kind: StringKind::Name,
            }),
            TokenKind::Integer(value) if token.starts_with_digit() => {
                self.number_or_reference(token, value)
            }
            TokenKind::Integer(value) => ObjectVariant::Integer(value),
            TokenKind::Real(value) => ObjectVariant::Real(value),
            _ => return Err(unexpected_token(Some(token))),
        })
    }

    /// Builds the object a keyword token denotes.
    fn keyword_object(&mut self, token: Token<'a>) -> Result<ObjectVariant, ParserError> {
        Ok(match token.kind {
            TokenKind::Keyword(b"true") => ObjectVariant::Boolean(true),
            TokenKind::Keyword(b"false") => ObjectVariant::Boolean(false),
            TokenKind::Keyword(b"null") => ObjectVariant::Null,
            TokenKind::Keyword(b"xref") => {
                ObjectVariant::CrossReferenceTable(self.cross_reference_table_after_keyword()?)
            }
            _ => return Err(unexpected_token(Some(token))),
        })
    }

    /// Parses a single PDF object from the input stream at the current position.
    ///
    /// Dispatches to the appropriate sub-parser based on the next token. Enforces a maximum
    /// nesting depth to guard against deeply recursive structures.
    pub fn parse_object(&mut self) -> Result<ObjectVariant, ParserError> {
        // Prevent excessive nesting depth.
        if self.current_nesting_depth >= Self::MAX_NESTING_DEPTH {
            return Err(ParserError::NestingDepthExceeded);
        }
        self.current_nesting_depth = self.current_nesting_depth.saturating_add(1);
        let result = self.parse_object_internal();
        self.current_nesting_depth = self.current_nesting_depth.saturating_sub(1);
        result
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {

    use super::*;

    #[test]
    fn at_offset_creates_an_independent_parser() {
        let parser = PdfParser::from(b"0 1".as_slice());
        let mut fork = parser.at_offset(2).unwrap();

        assert_eq!(fork.parse_number().unwrap(), ObjectVariant::Integer(1));
        assert_eq!(parser.position(), 0);
        assert_eq!(fork.position(), 3);
    }

    #[test]
    fn at_offset_accepts_end_of_input() {
        let input = b"data";
        let parser = PdfParser::from(input.as_slice());
        let fork = parser.at_offset(input.len()).unwrap();

        assert_eq!(fork.position(), input.len());
        assert_eq!(fork.peek_byte(), None);
    }

    #[test]
    fn at_offset_rejects_positions_beyond_input() {
        let parser = PdfParser::from(b"data".as_slice());

        assert_eq!(
            parser.at_offset(5).err().unwrap(),
            ParserError::InvalidOffset {
                offset: 5,
                input_length: 4,
            }
        );
    }

    #[test]
    fn token_start_requires_input_start_or_a_preceding_delimiter() {
        let parser = PdfParser::from(b"ab cd/ef".as_slice());

        assert!(parser.is_token_start_at(0));
        assert!(!parser.is_token_start_at(1));
        assert!(parser.is_token_start_at(3));
        assert!(parser.is_token_start_at(6));
        assert!(!parser.is_token_start_at(8));
        assert!(!parser.is_token_start_at(9));
    }

    #[test]
    fn test_unexpected_token() {
        let input = b"%PDF-1.3
 ";
        let mut parser = PdfParser::from(input.as_slice());
        let result = parser.parse_object();
        assert!(result.is_ok());
    }

    #[test]
    fn test_read_number_stops_at_first_non_digit_for_best_effort() {
        let mut parser = PdfParser::from(b"123abc".as_slice());

        let number = parser.read_number::<usize>().unwrap();

        assert_eq!(number, 123);
        assert_eq!(parser.remaining_input(), b"abc");
    }

    #[test]
    fn test_read_number_returns_error_on_non_digit_input() {
        let mut parser = PdfParser::from(b"/123".as_slice());

        let error = parser.read_number::<usize>().unwrap_err();

        assert_eq!(
            error,
            ParserError::UnexpectedTokenAt {
                token: "/".to_string(),
                position: 0,
            }
        );
    }

    #[test]
    fn test_read_keyword_error_reports_keyword_and_offset() {
        let mut parser = PdfParser::from(b"truefalse".as_slice());

        let error = parser.read_keyword(b"true").unwrap_err();

        assert_eq!(
            error,
            ParserError::MissingDelimiterAfterKeyword {
                keyword: "true".to_owned(),
                found: b'f',
                position: 4,
            }
        );
    }

    #[test]
    fn test_read_operator_name_reads_complete_regular_character_token() {
        let cases = [
            b"q ".as_slice(),
            b"T* ".as_slice(),
            b"d1 ".as_slice(),
            b"' ".as_slice(),
            b"\" ".as_slice(),
        ];

        for input in cases {
            let mut parser = PdfParser::from(input);
            let operator = parser.read_operator_name().unwrap();
            let expected = input
                .get(..input.len().saturating_sub(1))
                .expect("operator test input should contain trailing whitespace");

            assert_eq!(operator, expected);
            assert_eq!(parser.remaining_input(), b" ");
        }
    }

    #[test]
    fn test_read_operator_name_rejects_non_regular_character_start() {
        for input in [
            b"".as_slice(),
            b"/Name".as_slice(),
            b"(text)".as_slice(),
            b" value".as_slice(),
        ] {
            let mut parser = PdfParser::from(input);
            assert!(parser.read_operator_name().is_err());
        }
    }

    mod skip_whitespace_and_comments {
        use super::*;

        fn remaining<'a>(p: &'a PdfParser<'a>) -> &'a [u8] {
            p.remaining_input()
        }

        #[test]
        fn empty_input() {
            let mut p = PdfParser::from(b"".as_slice());
            p.skip_whitespace_and_comments();
            assert_eq!(remaining(&p), b"");
        }

        #[test]
        fn no_whitespace_or_comments() {
            let mut p = PdfParser::from(b"content".as_slice());
            p.skip_whitespace_and_comments();
            assert_eq!(remaining(&p), b"content");
        }

        #[test]
        fn spaces_and_tabs_only() {
            let mut p = PdfParser::from(b"   \t   content".as_slice());
            p.skip_whitespace_and_comments();
            assert_eq!(remaining(&p), b"content");
        }

        #[test]
        fn newlines_only() {
            let mut p = PdfParser::from(b"\n\r\r\n\ncontent".as_slice());
            p.skip_whitespace_and_comments();
            assert_eq!(remaining(&p), b"content");
        }

        #[test]
        fn comment_terminated_by_lf() {
            let mut p = PdfParser::from(b"% comment\ncontent".as_slice());
            p.skip_whitespace_and_comments();
            assert_eq!(remaining(&p), b"content");
        }

        #[test]
        fn comment_terminated_by_cr() {
            let mut p = PdfParser::from(b"% comment\rcontent".as_slice());
            p.skip_whitespace_and_comments();
            assert_eq!(remaining(&p), b"content");
        }

        #[test]
        fn comment_terminated_by_crlf() {
            let mut p = PdfParser::from(b"% comment\r\ncontent".as_slice());
            p.skip_whitespace_and_comments();
            assert_eq!(remaining(&p), b"content");
        }

        /// A comment with no trailing newline runs to end-of-file.
        #[test]
        fn comment_at_end_of_file() {
            let mut p = PdfParser::from(b"% no newline".as_slice());
            p.skip_whitespace_and_comments();
            assert_eq!(remaining(&p), b"");
        }

        #[test]
        fn empty_comment_body() {
            let mut p = PdfParser::from(b"%\ncontent".as_slice());
            p.skip_whitespace_and_comments();
            assert_eq!(remaining(&p), b"content");
        }

        #[test]
        fn multiple_consecutive_comments() {
            let mut p = PdfParser::from(b"% first\n% second\n% third\ncontent".as_slice());
            p.skip_whitespace_and_comments();
            assert_eq!(remaining(&p), b"content");
        }

        #[test]
        fn whitespace_before_comment() {
            let mut p = PdfParser::from(b"   % comment\ncontent".as_slice());
            p.skip_whitespace_and_comments();
            assert_eq!(remaining(&p), b"content");
        }

        #[test]
        fn whitespace_after_comment() {
            let mut p = PdfParser::from(b"% comment\n   content".as_slice());
            p.skip_whitespace_and_comments();
            assert_eq!(remaining(&p), b"content");
        }

        #[test]
        fn mixed_whitespace_and_comments() {
            let input = b"\n% line 1\n\n% line 2\r\n  content";
            let mut p = PdfParser::from(input.as_slice());
            p.skip_whitespace_and_comments();
            assert_eq!(remaining(&p), b"content");
        }

        /// `%` inside a comment body does not start a nested comment.
        #[test]
        fn percent_inside_comment_body() {
            let mut p = PdfParser::from(b"% 50% off\ncontent".as_slice());
            p.skip_whitespace_and_comments();
            assert_eq!(remaining(&p), b"content");
        }

        /// High bytes (e.g. binary PDF marker `%âãÏÓ`) are treated as comment body.
        #[test]
        fn high_byte_chars_in_comment() {
            let mut p = PdfParser::from(b"% \xe2\xe3\xcf\xd3\ncontent".as_slice());
            p.skip_whitespace_and_comments();
            assert_eq!(remaining(&p), b"content");
        }

        /// NUL bytes inside a comment body are consumed without error.
        #[test]
        fn nul_byte_in_comment_body() {
            let mut p = PdfParser::from(b"% text\x00more\ncontent".as_slice());
            p.skip_whitespace_and_comments();
            assert_eq!(remaining(&p), b"content");
        }

        /// `%%` is tokenised as `DoublePercent`, not `Percent`, but `%%EOF`
        /// is specifically detected and preserved for the caller.
        #[test]
        fn double_percent_eof_not_skipped() {
            let mut p = PdfParser::from(b"%%EOF".as_slice());
            p.skip_whitespace_and_comments();
            assert_eq!(remaining(&p), b"%%EOF");
        }

        /// `%%EOF` followed by a newline is still preserved.
        #[test]
        fn double_percent_eof_with_trailing_newline_not_skipped() {
            let mut p = PdfParser::from(b"%%EOF\n".as_slice());
            p.skip_whitespace_and_comments();
            assert_eq!(remaining(&p), b"%%EOF\n");
        }

        /// `%%%` followed by comment text is an ordinary comment and must be skipped.
        #[test]
        fn triple_percent_comment_skipped() {
            let input = b"%%% FType3A stroked red 'rect' = 97 or 'a'\ncontent";
            let mut p = PdfParser::from(input.as_slice());
            p.skip_whitespace_and_comments();
            assert_eq!(remaining(&p), b"content");
        }

        /// `%%` followed by non-`EOF` text is a comment and must be skipped.
        #[test]
        fn double_percent_non_eof_comment_skipped() {
            let mut p = PdfParser::from(b"%% this is a comment\ncontent".as_slice());
            p.skip_whitespace_and_comments();
            assert_eq!(remaining(&p), b"content");
        }

        /// `%%EOFOO` does not match the `%%EOF` marker (no delimiter after `EOF`).
        #[test]
        fn double_percent_eofoo_is_comment() {
            let mut p = PdfParser::from(b"%%EOFOO\ncontent".as_slice());
            p.skip_whitespace_and_comments();
            assert_eq!(remaining(&p), b"content");
        }

        /// `%%` followed by nothing (bare `%%` at end of input) is consumed as a comment.
        #[test]
        fn bare_double_percent_at_eof() {
            let mut p = PdfParser::from(b"%%".as_slice());
            p.skip_whitespace_and_comments();
            assert_eq!(remaining(&p), b"");
        }

        /// CRLF is consumed as a single two-byte EOL sequence.
        #[test]
        fn crlf_consumed_as_single_eol() {
            let mut p = PdfParser::from(b"% first\r\n% second\ncontent".as_slice());
            p.skip_whitespace_and_comments();
            assert_eq!(remaining(&p), b"content");
        }

        /// Whitespace-only input spanning all PDF whitespace character values.
        #[test]
        fn all_pdf_whitespace_chars() {
            // NUL, HT, LF, FF, CR, SP
            let mut p = PdfParser::from(b"\x00\t\n\x0C\r content".as_slice());
            p.skip_whitespace_and_comments();
            assert_eq!(remaining(&p), b"content");
        }
    }

    #[test]
    fn test_parse_boolean_valid() {
        let valid_inputs: Vec<(&[u8], bool)> = vec![
            (b"true ", true),
            (b"false ", false),
            (b"true\n", true),
            (b"false\t", false),
        ];

        for (input, expected) in valid_inputs {
            let mut parser = PdfParser::from(input);
            let value = parser.parse_object().unwrap();
            assert_eq!(
                value,
                ObjectVariant::Boolean(expected),
                "Failed to parse `{}`",
                String::from_utf8_lossy(input)
            );
        }
    }

    #[test]
    fn test_parse_boolean_invalid() {
        let invalid_inputs: Vec<&[u8]> = vec![b"tru ", b"fals ", b"truefalse", b"false123"];

        for input in invalid_inputs {
            let mut parser = PdfParser::from(input);
            let result = parser.parse_object();
            assert!(
                result.is_err(),
                "Expected error for invalid input `{}`",
                String::from_utf8_lossy(input)
            );
        }
    }

    #[test]
    fn test_null_object() {
        let valid_inputs: Vec<&[u8]> = vec![
            b"null\n",
            b"null\t",
            b"null ",
            b"null<",
            b"null>",
            b"null[",
            b"null]",
            b"null{",
            b"null}",
            b"null(abc)",
        ];

        for input in valid_inputs {
            let mut parser = PdfParser::from(input);
            let result = parser.parse_object();
            assert_eq!(
                result,
                Ok(ObjectVariant::Null),
                "Failed to parse `{}`",
                String::from_utf8_lossy(input)
            );
        }
        let invalid_inputs: Vec<&[u8]> = vec![
            b"nullabc\n",
            b"null123\n",
            b"nulla",
            b"nullobj\n",
            b"nullobj<",
            b"nullobj>",
            b"nullobj[",
            b"nullobj]",
            b"nullobj{",
            b"nullobj}",
        ];
        for input in invalid_inputs {
            let mut parser = PdfParser::from(input);
            let result = parser.parse_object();
            assert!(
                result.is_err(),
                "Expected error for invalid input `{}`",
                String::from_utf8_lossy(input)
            );
        }
    }

    #[test]
    fn parse_object_reports_untokenized_byte_instead_of_end_of_file() {
        for input in [b" }".as_slice(), b"{"] {
            let mut parser = PdfParser::from(input);
            let result = parser.parse_object();
            assert!(
                matches!(result, Err(ParserError::UnexpectedTokenAt { .. })),
                "Expected an error for `{}`, got {result:?}",
                String::from_utf8_lossy(input)
            );
        }

        let mut parser = PdfParser::from(b"  ".as_slice());
        assert_eq!(parser.parse_object(), Ok(ObjectVariant::EndOfFile));
    }
}
