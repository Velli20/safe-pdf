//! Numbers for words.

use std::collections::HashMap;

/// Numbers the different words of both documents, so that comparing them is fast.
#[derive(Debug, Default)]
pub(crate) struct Vocabulary {
    /// The number of each word.
    numbers: HashMap<String, WordNumber>,
}

/// The number of a word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct WordNumber(usize);

impl Vocabulary {
    /// The number of `word`.
    pub(crate) fn number(&mut self, word: String) -> WordNumber {
        let next = WordNumber(self.numbers.len());
        *self.numbers.entry(word).or_insert(next)
    }
}
