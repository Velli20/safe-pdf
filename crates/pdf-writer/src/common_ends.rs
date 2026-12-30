//! What a text and its replacement have in common.

use std::ops::Range;

/// The characters that old and new text have in common.
pub(crate) struct CommonEnds {
    /// The number of them at the start.
    pub(crate) prefix: usize,
    /// The number of them at the end, apart from those at the start.
    pub(crate) suffix: usize,
}

impl CommonEnds {
    /// Compares `old` with `new`.
    pub(crate) fn new(old: &[char], new: &str) -> Self {
        let is_same = |(old, new): &(&char, char)| *old == new;
        let prefix = old.iter().zip(new.chars()).take_while(is_same).count();
        let shortest = old.len().min(new.chars().count());
        let suffix = old
            .iter()
            .rev()
            .zip(new.chars().rev())
            .take(shortest.saturating_sub(prefix))
            .take_while(is_same)
            .count();
        Self { prefix, suffix }
    }

    /// The part of `characters`, the range of the old text, between them.
    pub(crate) fn trim(&self, characters: &Range<usize>) -> Range<usize> {
        let start = characters.start.saturating_add(self.prefix);
        start..characters.end.saturating_sub(self.suffix)
    }

    /// The part of `new`, the new text, between them.
    pub(crate) fn trim_text(&self, new: &str) -> String {
        let kept = new.chars().count().saturating_sub(self.suffix);
        new.chars().take(kept).skip(self.prefix).collect()
    }
}
