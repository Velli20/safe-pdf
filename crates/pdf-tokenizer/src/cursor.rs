/// A lexer position that also names the segment it is in, so a lexer reading a sequence
/// of byte slices can return to an earlier one.
///
/// Cursors order by segment, then by offset, which is the order the lexer reads them in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Cursor {
    /// The index of the segment in the lexer's sequence; always 0 for a single input.
    pub segment: usize,
    /// The byte offset within that segment.
    pub offset: usize,
}

impl Cursor {
    /// Returns the cursor one byte after this one, in the same segment.
    #[must_use]
    pub fn next_byte(self) -> Self {
        Self {
            offset: self.offset.saturating_add(1),
            ..self
        }
    }
}
