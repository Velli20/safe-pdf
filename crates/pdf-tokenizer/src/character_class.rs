//! Byte classes of the PDF lexical grammar (ISO 32000-1:2008 §7.2.2).

/// Returns whether `byte` is PDF whitespace (NUL, HT, LF, FF, CR, or SP).
#[inline]
pub const fn is_pdf_whitespace(byte: u8) -> bool {
    matches!(byte, b'\0' | b'\t' | b'\n' | b'\x0C' | b'\r' | b' ')
}

/// Returns whether `byte` ends a regular-character run: PDF whitespace or a delimiter.
#[inline]
pub const fn is_pdf_delimiter(byte: u8) -> bool {
    is_pdf_whitespace(byte)
        || matches!(
            byte,
            b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
        )
}

/// Returns whether `byte` is a regular PDF character: neither whitespace nor a delimiter.
#[inline]
pub const fn is_pdf_regular_character(byte: u8) -> bool {
    !is_pdf_delimiter(byte)
}
