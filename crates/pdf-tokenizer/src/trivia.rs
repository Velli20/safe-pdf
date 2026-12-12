//! Whitespace and comments, which separate tokens and carry no meaning of their own.

use crate::character_class::{is_pdf_delimiter, is_pdf_whitespace};

/// The marker that ends a revision of a PDF file.
pub(crate) const EOF_MARKER: &[u8] = b"%%EOF";

/// How trivia skipping treats a `%%EOF` marker.
///
/// A comment runs from `%` to the next CR or LF (ISO 32000-1:2008 §7.2.3). In the file
/// structure `%%EOF` is not a comment but the marker that ends a revision, so it is kept
/// as a token. Grammars embedded in streams give it no meaning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TriviaMode {
    /// `%%EOF` ends the trivia and is lexed as an end-of-file marker: the file structure.
    KeepEofMarker,
    /// `%%EOF` is an ordinary comment: content streams, CMaps, and scans that read past
    /// earlier revisions.
    EofMarkerIsComment,
}

impl TriviaMode {
    /// Returns the offset of the first byte at or after `position` that is neither
    /// whitespace nor inside a comment.
    #[inline]
    pub fn skip(self, input: &[u8], position: usize) -> usize {
        let is_trivia = |byte: Option<&u8>| matches!(byte, Some(&byte) if is_pdf_whitespace(byte) || byte == b'%');
        if !is_trivia(input.get(position)) {
            return position;
        }
        // Tokens are most often separated by a single space.
        let next = position.saturating_add(1);
        if input.get(position) == Some(&b' ') && !is_trivia(input.get(next)) {
            return next;
        }
        self.skip_from_trivia(input, position)
    }

    /// Skips trivia that starts at `position`; kept out of line so [`Self::skip`] inlines
    /// to a few byte tests for no trivia or a single space.
    #[inline(never)]
    fn skip_from_trivia(self, input: &[u8], mut position: usize) -> usize {
        // Plain loops rather than iterator chains: under the size-optimized profile the
        // per-byte closure of `take_while` is not inlined.
        loop {
            while matches!(input.get(position), Some(&byte) if is_pdf_whitespace(byte)) {
                position = position.saturating_add(1);
            }

            let rest = input.get(position..).unwrap_or_default();
            if rest.first() != Some(&b'%')
                || (self == Self::KeepEofMarker && starts_with_eof_marker(rest))
            {
                return position;
            }

            while matches!(input.get(position), Some(&byte) if byte != b'\n' && byte != b'\r') {
                position = position.saturating_add(1);
            }
        }
    }
}

/// Returns whether `input` begins with a `%%EOF` marker that ends at a delimiter or at the
/// end of input.
pub fn starts_with_eof_marker(input: &[u8]) -> bool {
    input
        .strip_prefix(EOF_MARKER)
        .is_some_and(|rest| rest.first().is_none_or(|byte| is_pdf_delimiter(*byte)))
}
