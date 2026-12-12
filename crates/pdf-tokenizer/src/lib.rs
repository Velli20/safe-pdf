//! The PDF lexical grammar: whitespace, comments, and the tokens between them
//! (ISO 32000-1:2008 §7.2).

pub mod character_class;
mod cursor;
mod lexer;
mod segments;
mod token;
mod trivia;

pub use cursor::Cursor;
pub use lexer::Lexer;
pub use segments::Segments;
pub use token::{Token, TokenKind};
pub use trivia::{TriviaMode, starts_with_eof_marker};

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn test_tokenize_number() {
        let mut lexer = Lexer::new(b"123", TriviaMode::KeepEofMarker);
        let token = lexer.next_token().unwrap();
        assert_eq!(token.kind, TokenKind::Integer(123));
        assert_eq!(lexer.next_token(), None);
    }

    #[test]
    fn read_while_returns_matching_prefix_and_stops_at_first_mismatch() {
        let mut lexer = Lexer::new(b"123abc", TriviaMode::KeepEofMarker);

        assert_eq!(lexer.read_while(|byte| byte.is_ascii_digit()), b"123");
        assert_eq!(lexer.position(), 3);
        assert_eq!(lexer.remaining(), b"abc");
    }

    #[test]
    fn read_while_consumes_the_entire_remaining_input() {
        let mut lexer = Lexer::new(b"123", TriviaMode::KeepEofMarker);

        assert_eq!(lexer.read_while(|byte| byte.is_ascii_digit()), b"123");
        assert_eq!(lexer.position(), 3);
        assert!(lexer.remaining().is_empty());
    }
}
