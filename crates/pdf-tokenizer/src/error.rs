use thiserror::Error;

/// An error that can occur while lexing PDF syntax.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum LexError {
    /// A numeric lexeme that is not a valid or finite number, such as `-` before `-`
    /// or `.` alone.
    #[error("Invalid number '{lexeme}' at byte offset {start}")]
    InvalidNumber {
        /// The lexeme as written.
        lexeme: String,
        /// The offset of the lexeme's first byte.
        start: usize,
    },
    /// A `+` or `-` at the end of the input.
    #[error("Sign at byte offset {start} ends the input")]
    SignAtEndOfInput {
        /// The offset of the sign.
        start: usize,
    },
    /// A literal string whose parentheses never balance.
    #[error("Literal string at byte offset {start} has no closing parenthesis")]
    UnterminatedLiteralString {
        /// The offset of the opening parenthesis.
        start: usize,
    },
    /// A hexadecimal string with no closing `>`.
    #[error("Hexadecimal string at byte offset {start} has no closing '>'")]
    UnterminatedHexString {
        /// The offset of the opening `<`.
        start: usize,
    },
    /// A raw read of more bytes than remain.
    #[error("Expected {expected} bytes, but only {available} remain")]
    UnexpectedEndOfFile {
        /// The number of bytes requested.
        expected: usize,
        /// The number of bytes remaining.
        available: usize,
    },
}

impl LexError {
    /// Returns where lexing resumes after this error for a token starting at `start`.
    ///
    /// An invalid number is skipped so that recovering parsers make progress; for the
    /// other errors the cursor stays at the token.
    pub fn resume_position(&self, start: usize) -> usize {
        match self {
            Self::InvalidNumber { lexeme, .. } => start.saturating_add(lexeme.len()),
            _ => start,
        }
    }
}
