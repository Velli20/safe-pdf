use crate::{
    character_class::is_pdf_regular_character,
    cursor::Cursor,
    segments::Segments,
    token::{Token, TokenKind},
    trivia::{EOF_MARKER, TriviaMode},
};

/// Reads whole PDF tokens from a byte slice, or from a sequence of them, skipping the
/// whitespace and comments before each one.
///
/// A sequence of slices reads as one input in which the end of each slice ends a token:
/// skipping trivia at the end of one slice continues at the start of the next. Raw reads
/// and [`Self::position`] work within the current slice.
///
/// Parsers read tokens with [`Self::next_token`] and [`Self::peek_token`] and never skip
/// trivia themselves. Regions whose bytes are data rather than syntax, such as stream
/// bodies and inline-image samples, are read with the raw methods ([`Self::read_exactly`],
/// [`Self::read_line_end`], [`Self::seek`]), which do not skip anything.
#[derive(Clone)]
pub struct Lexer<'a> {
    /// The slice the cursor is in.
    input: &'a [u8],
    position: usize,
    /// The slices read in order, or none for a single input.
    segments: &'a Segments<'a>,
    mode: TriviaMode,
    /// The index of `input` in `segments`. With `mode`, it fits in one word, which keeps
    /// the lexer as small as the hot parse loops need.
    segment: u32,
    /// The token after the cursor, lexed by [`Self::peek_token`]; `Some(None)` caches the
    /// end of input. Every raw read that moves the cursor clears it.
    peeked: Option<Option<Token<'a>>>,
}

impl<'a> Lexer<'a> {
    /// Creates a lexer at the start of `input` that skips trivia according to `mode`.
    pub fn new(input: &'a [u8], mode: TriviaMode) -> Self {
        Self {
            input,
            segments: &Segments::NONE,
            segment: 0,
            position: 0,
            mode,
            peeked: None,
        }
    }

    /// Creates a lexer at the start of the first of `segments`, which it reads in order.
    pub fn from_segments(segments: &'a Segments<'a>, mode: TriviaMode) -> Self {
        Self {
            input: segments.get(0).unwrap_or_default(),
            segments,
            ..Self::new(&[], mode)
        }
    }

    /// Returns the complete slice the cursor is in, independent of the cursor.
    pub fn input(&self) -> &'a [u8] {
        self.input
    }

    /// Returns the cursor's byte offset in the slice it is in.
    ///
    /// Peeking does not move the cursor, so this is the end of the last token read,
    /// before any trivia that follows it.
    pub fn position(&self) -> usize {
        self.position
    }

    /// Returns how this lexer treats a `%%EOF` marker.
    pub fn mode(&self) -> TriviaMode {
        self.mode
    }

    /// Moves the cursor to `offset` in the slice it is in.
    ///
    /// An offset past the end of the slice reads as its end.
    pub fn seek(&mut self, offset: usize) {
        self.position = offset;
        self.peeked = None;
    }

    /// Returns the cursor with the slice it is in.
    pub fn cursor(&self) -> Cursor {
        Cursor {
            segment: self.segment,
            offset: self.position,
        }
    }

    /// Moves the cursor to `cursor`, which may be in another slice of the sequence.
    pub fn seek_cursor(&mut self, cursor: Cursor) {
        if cursor.segment != self.segment
            && let Some(input) = self.segments.get(cursor.segment)
        {
            self.input = input;
            self.segment = cursor.segment;
        }
        self.seek(cursor.offset);
    }

    /// Returns the unread input from the cursor.
    pub fn remaining(&self) -> &'a [u8] {
        self.input.get(self.position..).unwrap_or_default()
    }

    /// Returns the byte at the cursor without consuming it.
    pub fn peek_byte(&self) -> Option<u8> {
        self.input.get(self.position).copied()
    }

    /// Consumes and returns the byte at the cursor.
    pub fn next_byte(&mut self) -> Option<u8> {
        let byte = self.peek_byte()?;
        self.seek(self.position.saturating_add(1));
        Some(byte)
    }

    /// Consumes the bytes from the cursor for which `condition` holds and returns them.
    pub fn read_while(&mut self, condition: impl Fn(u8) -> bool) -> &'a [u8] {
        let remaining = self.remaining();
        let length = remaining
            .iter()
            .take_while(|byte| condition(**byte))
            .count();
        self.seek(self.position.saturating_add(length));
        remaining.get(..length).unwrap_or_default()
    }

    /// Consumes and returns exactly `length` bytes from the cursor, or returns `None`
    /// without moving the cursor if fewer remain.
    pub fn read_exactly(&mut self, length: usize) -> Option<&'a [u8]> {
        let bytes = self.remaining().get(..length)?;
        self.seek(self.position.saturating_add(length));
        Some(bytes)
    }

    /// Consumes one end-of-line marker (CRLF, CR, or LF) at the cursor, if present.
    pub fn read_line_end(&mut self) {
        let length = match self.remaining() {
            [b'\r', b'\n', ..] => 2,
            [b'\r' | b'\n', ..] => 1,
            _ => return,
        };
        self.seek(self.position.saturating_add(length));
    }

    /// Moves the cursor past the trivia at it, to where the next token starts.
    ///
    /// For recovery code that inspects raw bytes at a token boundary; parsers read tokens
    /// instead.
    pub fn skip_trivia(&mut self) {
        self.position = self.token_start(self.mode);
    }

    /// Moves the cursor past the trivia at it as `mode` defines it.
    pub fn skip_trivia_with(&mut self, mode: TriviaMode) {
        if mode != self.mode {
            self.peeked = None;
        }
        self.position = self.token_start(mode);
    }

    /// Returns where the next token starts once the trivia at the cursor is skipped as
    /// `mode` defines it, moving into the next slice when the current one ends first.
    #[inline(always)]
    fn token_start(&mut self, mode: TriviaMode) -> usize {
        let start = mode.skip(self.input, self.position);
        if start < self.input.len() {
            return start;
        }
        self.token_start_in_next_segment(mode, start)
    }

    /// Returns where the next token starts when the current slice ends in trivia at
    /// `end`: in the first later slice that holds a token, else `end`.
    #[cold]
    #[inline(never)]
    fn token_start_in_next_segment(&mut self, mode: TriviaMode, end: usize) -> usize {
        let mut start = end;
        while self.enter_next_segment() {
            start = mode.skip(self.input, self.position);
            if start < self.input.len() {
                break;
            }
        }
        start
    }

    /// Moves the cursor to the start of the next slice, returning whether there is one.
    ///
    /// Trivia skipping does this by itself; raw reads that reach the end of a slice,
    /// where the slice end separates tokens, call it to continue.
    pub fn enter_next_segment(&mut self) -> bool {
        let Some(next) = self.segment.checked_add(1) else {
            return false;
        };
        let Some(input) = self.segments.get(next) else {
            return false;
        };
        self.input = input;
        self.segment = next;
        self.position = 0;
        self.peeked = None;
        true
    }

    /// Returns the first byte of the next token without lexing it.
    ///
    /// Probes that run at many offsets use this to reject a position before lexing a
    /// token, such as a string, whose length is unbounded.
    pub fn peek_token_start(&mut self) -> Option<u8> {
        self.skip_trivia();
        self.peek_byte()
    }

    /// Returns the next token without consuming it, or `None` at the end of input.
    pub fn peek_token(&mut self) -> Option<Token<'a>> {
        if let Some(token) = self.peeked {
            return token;
        }
        let token = match self.lex_at(self.mode.skip(self.input, self.position)) {
            Some(token) => Some(token),
            None => self.lex_in_next_segment(),
        };
        self.peeked = Some(token);
        token
    }

    /// Consumes and returns the next token, or `None` at the end of input.
    ///
    /// Every byte sequence lexes: a lexeme the grammar rejects, such as an invalid
    /// number or an unterminated string, is a token of its own kind, and the cursor moves
    /// past it like past any other token.
    pub fn next_token(&mut self) -> Option<Token<'a>> {
        let token = match self.peeked.take() {
            Some(token) => token,
            None => match self.lex_at(self.mode.skip(self.input, self.position)) {
                Some(token) => Some(token),
                None => self.lex_in_next_segment(),
            },
        };
        self.position = token.map_or(self.input.len(), |token| token.end());
        token
    }

    /// Lexes the first token of the later slices, once the current one has no more.
    #[cold]
    #[inline(never)]
    fn lex_in_next_segment(&mut self) -> Option<Token<'a>> {
        let start = self.token_start_in_next_segment(self.mode, self.input.len());
        self.lex_at(start)
    }

    /// Lexes the token that begins at `start`, which must not be trivia.
    fn lex_at(&self, start: usize) -> Option<Token<'a>> {
        let rest = self.input.get(start..).unwrap_or_default();
        let first = *rest.first()?;
        Some(Lexeme { rest, start }.token(first))
    }
}

/// Returns the value of the decimal digits `high` followed by `low`, or `None` when
/// there are more than fit in `u64` for certain.
fn decimal_value(high: &[u8], low: &[u8]) -> Option<u64> {
    // Up to 19 digits always fit in `u64`, so wrapping arithmetic never wraps.
    const MAX_U64_DIGITS: usize = 19;
    if high.len().saturating_add(low.len()) > MAX_U64_DIGITS {
        return None;
    }
    Some(high.iter().chain(low).fold(0_u64, |value, digit| {
        value
            .wrapping_mul(10)
            .wrapping_add(u64::from(digit.wrapping_sub(b'0')))
    }))
}

/// The unread input where one token starts.
struct Lexeme<'a> {
    rest: &'a [u8],
    start: usize,
}

impl<'a> Lexeme<'a> {
    /// Lexes the token at the start of `rest`, whose first byte is `first`.
    fn token(&self, first: u8) -> Token<'a> {
        let second = self.rest.get(1).copied();
        match first {
            b'0'..=b'9' | b'+' | b'-' | b'.' => self.number(),
            b'/' => self.name(),
            b'(' => self.literal_string(),
            b'<' if second == Some(b'<') => self.with_length(TokenKind::DictionaryOpen, 2),
            b'<' => self.hex_string(),
            b'>' if second == Some(b'>') => self.with_length(TokenKind::DictionaryClose, 2),
            b'>' => self.with_length(TokenKind::StrayCloseAngle, 1),
            b'[' => self.with_length(TokenKind::ArrayOpen, 1),
            b']' => self.with_length(TokenKind::ArrayClose, 1),
            b'{' => self.with_length(TokenKind::ProcedureOpen, 1),
            b'}' => self.with_length(TokenKind::ProcedureClose, 1),
            b')' => self.with_length(TokenKind::StrayCloseParenthesis, 1),
            // Trivia skipping stops at `%` only for a kept `%%EOF` marker.
            b'%' => self.with_length(TokenKind::EofMarker, EOF_MARKER.len()),
            _ => self.keyword(),
        }
    }

    /// Returns a token of `kind` spanning the first `length` bytes.
    fn with_length(&self, kind: TokenKind<'a>, length: usize) -> Token<'a> {
        Token {
            kind,
            start: self.start,
            lexeme: self.rest.get(..length).unwrap_or(self.rest),
        }
    }

    /// Returns the number of ASCII digits starting at `from`.
    ///
    /// A plain loop rather than an iterator chain: under the size-optimized profile the
    /// per-byte closure of `take_while` is not inlined.
    #[inline]
    fn digit_count(&self, from: usize) -> usize {
        let mut end = from;
        while matches!(self.rest.get(end), Some(b'0'..=b'9')) {
            end = end.saturating_add(1);
        }
        end.saturating_sub(from)
    }

    /// Returns the value of the integer `[sign]digits` spanning the first `length` bytes,
    /// or `None` when it does not fit in `i64`.
    fn integer_value(&self, sign: usize, length: usize) -> Option<i64> {
        let magnitude = decimal_value(self.rest.get(sign..length)?, &[])?;
        match self.rest.first() {
            Some(b'-') => 0_i64.checked_sub_unsigned(magnitude),
            _ => i64::try_from(magnitude).ok(),
        }
    }

    /// Returns the value of the real `[sign]integral.fraction` when it can be computed
    /// exactly with one division (Clinger's fast path).
    ///
    /// When the digits form a mantissa of at most 2^53 and there are at most 22
    /// fractional digits, both the mantissa and the power of ten are exact `f64` values,
    /// so their correctly rounded quotient is the same value `str::parse` returns.
    fn fast_real(&self, sign: usize, integral: usize, fraction: usize) -> Option<f64> {
        const MAX_EXACT_MANTISSA: u64 = 1 << 53;
        const POWERS_OF_TEN: [f64; 23] = [
            1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15,
            1e16, 1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
        ];
        const TWO_POW_32: f64 = 4_294_967_296.0;

        let integral_end = sign.saturating_add(integral);
        let fraction_start = integral_end.saturating_add(1);
        let integral_digits = self.rest.get(sign..integral_end)?;
        let fraction_digits = self
            .rest
            .get(fraction_start..fraction_start.saturating_add(fraction))?;
        if integral_digits.is_empty() && fraction_digits.is_empty() {
            return None;
        }

        let mantissa = decimal_value(integral_digits, fraction_digits)
            .filter(|mantissa| *mantissa <= MAX_EXACT_MANTISSA)?;
        let divisor = POWERS_OF_TEN.get(fraction)?;
        // Split into exact 32-bit halves: the workspace forbids `as` conversions.
        let high = f64::from(u32::try_from(mantissa >> 32).ok()?);
        let low = f64::from(u32::try_from(mantissa & u64::from(u32::MAX)).ok()?);
        let magnitude = (high * TWO_POW_32 + low) / divisor;
        Some(match self.rest.first() {
            Some(b'-') => -magnitude,
            _ => magnitude,
        })
    }

    /// Lexes `[sign][integral digits][.[fractional digits]]`.
    ///
    /// The lexeme stops at the first byte that cannot continue it, so glued input such as
    /// `61endobj` lexes as `61` followed by `endobj`. A lone sign followed by another
    /// token is zero, as some writers emit it in text arrays. Any other run that is not
    /// a finite number, such as `-` before `-` or a sign that ends the input, is an
    /// [`TokenKind::InvalidNumber`].
    fn number(&self) -> Token<'a> {
        let sign = usize::from(matches!(self.rest.first(), Some(b'+' | b'-')));
        let integral = self.digit_count(sign);
        let mut end = sign.saturating_add(integral);
        let is_real = self.rest.get(end) == Some(&b'.');

        if !is_real
            && integral > 0
            && let Some(integer) = self.integer_value(sign, end)
        {
            return self.with_length(TokenKind::Integer(integer), end);
        }

        if is_real {
            let fraction = self.digit_count(end.saturating_add(1));
            end = end.saturating_add(1).saturating_add(fraction);
            if let Some(value) = self.fast_real(sign, integral, fraction) {
                return self.with_length(TokenKind::Real(value), end);
            }
        }

        if sign == 1
            && integral == 0
            && !is_real
            && !matches!(self.rest.get(end), None | Some(b'+' | b'-'))
        {
            return self.with_length(TokenKind::Integer(0), end);
        }

        // A real, an integer outside the `i64` range (read as a real, as other readers
        // do), or an invalid lexeme such as `-` before `-`. A number too long for `f64`
        // parses as infinity and is rejected, so every number is finite.
        let lexeme = self.rest.get(..end).unwrap_or_default();
        // Every byte is a sign, digit, or point, so the lexeme is ASCII and borrowed.
        let kind = String::from_utf8_lossy(lexeme)
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
            .map_or(TokenKind::InvalidNumber, TokenKind::Real);
        self.with_length(kind, end)
    }

    /// Lexes `/` and the regular characters that follow it.
    fn name(&self) -> Token<'a> {
        let body = self.rest.get(1..).unwrap_or_default();
        let length = body
            .iter()
            .take_while(|byte| is_pdf_regular_character(**byte))
            .count();
        let lexeme = self
            .rest
            .get(..length.saturating_add(1))
            .unwrap_or(self.rest);
        Token {
            kind: TokenKind::Name(body.get(..length).unwrap_or_default()),
            start: self.start,
            lexeme,
        }
    }

    /// Lexes a literal string through the parenthesis that balances its opening one.
    ///
    /// A backslash escapes the byte after it, so `\(` and `\)` do not count. A string
    /// that never balances runs to the end of the input.
    fn literal_string(&self) -> Token<'a> {
        let mut depth = 0_usize;
        let mut bytes = self.rest.iter().enumerate().skip(1);
        while let Some((index, byte)) = bytes.next() {
            match byte {
                b'\\' => {
                    let _ = bytes.next();
                }
                b'(' => depth = depth.saturating_add(1),
                b')' if depth == 0 => {
                    let body = self.rest.get(1..index).unwrap_or_default();
                    return self
                        .with_length(TokenKind::LiteralString(body), index.saturating_add(1));
                }
                b')' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        let body = self.rest.get(1..).unwrap_or_default();
        self.with_length(TokenKind::UnterminatedLiteralString(body), self.rest.len())
    }

    /// Lexes a hexadecimal string through its closing `>`. A string without one runs to
    /// the end of the input.
    fn hex_string(&self) -> Token<'a> {
        let body = self.rest.get(1..).unwrap_or_default();
        match body.iter().position(|byte| *byte == b'>') {
            Some(length) => self.with_length(
                TokenKind::HexString(body.get(..length).unwrap_or_default()),
                length.saturating_add(2),
            ),
            None => self.with_length(TokenKind::UnterminatedHexString(body), self.rest.len()),
        }
    }

    /// Lexes a run of regular characters.
    fn keyword(&self) -> Token<'a> {
        // Trivia skipping guarantees a regular first byte; counting at least one byte
        // keeps the cursor moving even if it did not.
        let length = self
            .rest
            .iter()
            .take_while(|byte| is_pdf_regular_character(**byte))
            .count()
            .max(1);
        let lexeme = self.rest.get(..length).unwrap_or_default();
        Token {
            kind: TokenKind::Keyword(lexeme),
            start: self.start,
            lexeme,
        }
    }
}
