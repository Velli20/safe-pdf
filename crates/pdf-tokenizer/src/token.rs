//! Tokens of the PDF lexical grammar.

/// What a token is, with the value or raw bytes it carries.
///
/// Strings and names carry their raw bytes; decoding escape sequences is left to the
/// parser so that a token that is only peeked at never allocates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TokenKind<'a> {
    /// An integer, such as `42` or `-7`.
    Integer(i64),
    /// A real number, such as `.5` or `-3.25`, or an integer too large for `i64`.
    Real(f64),
    /// A run of signs, digits, and points that is not a finite number, such as `-`
    /// before `-`, a lone `.`, or a sign that ends the input.
    InvalidNumber,
    /// A name: the bytes after `/`, with `#xx` escapes not yet decoded.
    Name(&'a [u8]),
    /// A literal string: the bytes between the outer parentheses, escapes not yet decoded.
    LiteralString(&'a [u8]),
    /// A hexadecimal string: the bytes between `<` and `>`, not yet validated.
    HexString(&'a [u8]),
    /// A literal string whose parentheses never balance: the bytes after `(` through the
    /// end of the input.
    UnterminatedLiteralString(&'a [u8]),
    /// A hexadecimal string with no closing `>`: the bytes after `<` through the end of
    /// the input.
    UnterminatedHexString(&'a [u8]),
    /// `[`.
    ArrayOpen,
    /// `]`.
    ArrayClose,
    /// `<<`.
    DictionaryOpen,
    /// `>>`.
    DictionaryClose,
    /// `{`, which opens a PostScript procedure.
    ProcedureOpen,
    /// `}`, which closes a PostScript procedure.
    ProcedureClose,
    /// A `)` without a matching `(`.
    StrayCloseParenthesis,
    /// A `>` that is not part of `>>` or a hexadecimal string.
    StrayCloseAngle,
    /// A run of regular characters that is not a number: `obj`, `R`, `true`, an operator.
    Keyword(&'a [u8]),
    /// The `%%EOF` marker, lexed only when trivia keeps it.
    EofMarker,
}

/// A token and where it was written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Token<'a> {
    /// What the token is.
    pub kind: TokenKind<'a>,
    /// The offset of the token's first byte in the input.
    pub start: usize,
    /// The token's bytes as written, including delimiters such as `/`, `(`, or `<<`.
    pub lexeme: &'a [u8],
}

impl Token<'_> {
    /// Returns the offset just past the token's last byte.
    pub fn end(&self) -> usize {
        self.start.saturating_add(self.lexeme.len())
    }

    /// Returns whether the token is the keyword `keyword`.
    pub fn is_keyword(&self, keyword: &[u8]) -> bool {
        matches!(self.kind, TokenKind::Keyword(found) if found == keyword)
    }

    /// Returns the value of an integer written with digits only, as object numbers,
    /// generations, and cross-reference fields are, when it fits in `T`.
    pub fn unsigned<T: TryFrom<i64>>(&self) -> Option<T> {
        match self.kind {
            TokenKind::Integer(value) if self.starts_with_digit() => T::try_from(value).ok(),
            _ => None,
        }
    }

    /// Returns whether the token's first byte is an ASCII digit.
    pub fn starts_with_digit(&self) -> bool {
        self.lexeme.first().is_some_and(u8::is_ascii_digit)
    }
}
