/// Byte slices that a lexer reads in order as one input, in which the end of each slice
/// ends a token, such as the streams of a content stream array.
///
/// A lexer holds these by reference, so reading a single slice costs it one pointer.
pub struct Segments<'a> {
    slices: &'a [&'a [u8]],
}

impl<'a> Segments<'a> {
    /// No slices, for a lexer that reads a single input.
    pub(crate) const NONE: Segments<'static> = Segments { slices: &[] };

    /// Wraps `slices`, read in order.
    pub fn new(slices: &'a [&'a [u8]]) -> Self {
        Self { slices }
    }

    /// Returns the slice at `index`.
    pub(crate) fn get(&self, index: u32) -> Option<&'a [u8]> {
        self.slices.get(usize::try_from(index).ok()?).copied()
    }
}
