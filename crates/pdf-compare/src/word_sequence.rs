//! Text as a sequence of words to compare.

use std::ops::Range;

use crate::{
    document_text::{DocumentLine, DocumentText},
    letters::{Letters, without_inner_hyphens},
    text_range::TextRange,
    vocabulary::{Vocabulary, WordNumber},
};

/// Words of a document in the order they are compared.
#[derive(Debug, Default)]
pub(crate) struct WordSequence {
    /// The number of each word, without hyphens in it. Words with equal ones are aligned.
    pub(crate) keys: Vec<WordNumber>,
    /// What else is known of each word.
    entries: Vec<SequenceEntry>,
    /// The words of the document that the entries stand for.
    words: Vec<usize>,
}

/// A word that is compared.
#[derive(Debug)]
struct SequenceEntry {
    /// Its parts among the words of the sequence. There are several when it is divided at the end
    /// of a line.
    parts: Range<usize>,
    /// The number of the word as it is written; `None` when it is divided, and it is not known
    /// whether it has a hyphen.
    spelling: Option<WordNumber>,
}

/// Part of a word that is divided at the end of a line, before the rest is read.
struct DividedWord {
    /// Where its parts start among the words of the sequence.
    first_part: usize,
    /// The letters, with the hyphens that divide it.
    letters: String,
}

/// Joins the parts of words while a sequence is read.
struct SequenceReader<'a> {
    /// Numbers the words.
    vocabulary: &'a mut Vocabulary,
    /// What was read so far.
    sequence: WordSequence,
    /// The word that continues on the next line.
    divided: Option<DividedWord>,
}

impl SequenceReader<'_> {
    /// Reads `line` of `document`. `has_next` tells whether another line follows.
    fn read_line(&mut self, document: &DocumentText, line: &DocumentLine, has_next: bool) {
        for (index, word) in line.words.clone().zip(document.words_of(line)) {
            let letters = Letters(&word.text);
            let is_last = index.saturating_add(1) == line.words.end;
            let is_divided = is_last && has_next && letters.ends_with_hyphen();
            self.read_word(index, letters, is_divided);
        }
    }

    /// Reads the word with this `index` in the document. `is_divided` tells whether the next one
    /// can be the rest of it.
    fn read_word(&mut self, index: usize, letters: Letters<'_>, is_divided: bool) {
        let text = letters.normalized();
        if text.is_empty() {
            return;
        }
        let first_part = self.sequence.words.len();
        self.sequence.words.push(index);

        let is_whole = self.divided.is_none() && !is_divided;
        let mut word = self.divided.take().unwrap_or_else(|| DividedWord {
            first_part,
            letters: String::new(),
        });
        word.letters.push_str(&text);
        if is_divided {
            self.divided = Some(word);
            return;
        }
        let key = without_inner_hyphens(&word.letters);
        let key = self.vocabulary.number(key);
        let spelling = is_whole.then(|| self.vocabulary.number(word.letters));
        self.sequence.push(key, spelling, word.first_part);
    }
}

impl WordSequence {
    /// The sequence of the words in `lines` of `document`. Words that end a line with a
    /// hyphen are joined with the next one.
    pub(crate) fn of_lines(
        document: &DocumentText,
        lines: &[usize],
        vocabulary: &mut Vocabulary,
    ) -> Self {
        let mut reader = SequenceReader {
            vocabulary,
            sequence: Self::default(),
            divided: None,
        };
        let lines = lines.iter().filter_map(|line| document.lines.get(*line));
        let mut lines = lines.peekable();
        while let Some(line) = lines.next() {
            reader.read_line(document, line, lines.peek().is_some());
        }
        reader.sequence
    }

    /// Appends the line with this `index` in `document`, with its words written as in `spelling`.
    pub(crate) fn add_line(
        &mut self,
        document: &DocumentText,
        index: usize,
        spelling: &str,
        vocabulary: &mut Vocabulary,
    ) {
        let Some(line) = document.lines.get(index) else {
            return;
        };
        for (word, letters) in line.words.clone().zip(spelling.split(' ')) {
            let first_part = self.words.len();
            self.words.push(word);
            let number = vocabulary.number(letters.to_owned());
            self.push(number, Some(number), first_part);
        }
    }

    /// Appends the word whose parts are the last ones, from `first_part`.
    fn push(&mut self, key: WordNumber, spelling: Option<WordNumber>, first_part: usize) {
        self.keys.push(key);
        self.entries.push(SequenceEntry {
            parts: first_part..self.words.len(),
            spelling,
        });
    }

    /// The number of words.
    pub(crate) fn len(&self) -> usize {
        self.keys.len()
    }

    /// Whether the word at `index` is the same as the one of `other` at `other_index`.
    pub(crate) fn is_same_word(&self, index: usize, other: &Self, other_index: usize) -> bool {
        if self.keys.get(index) != other.keys.get(other_index) {
            return false;
        }
        let spelling = self.entries.get(index).and_then(|entry| entry.spelling);
        let other = other.entries.get(other_index);
        let other = other.and_then(|entry| entry.spelling);
        spelling.is_none() || other.is_none() || spelling == other
    }

    /// The words of the document that the words `range` stand for.
    pub(crate) fn document_words(&self, range: Range<usize>) -> impl Iterator<Item = usize> {
        let entries = self.entries.get(range).unwrap_or_default().iter();
        let parts = entries.filter_map(|entry| self.words.get(entry.parts.clone()));
        parts.flatten().copied()
    }

    /// The words of the document that the word at `index` stands for.
    pub(crate) fn parts(&self, index: usize) -> &[usize] {
        let entry = self.entries.get(index);
        let parts = entry.and_then(|entry| self.words.get(entry.parts.clone()));
        parts.unwrap_or_default()
    }

    /// The index of the page of `document` on which the word at `index` starts.
    pub(crate) fn page_of(&self, document: &DocumentText, index: usize) -> Option<usize> {
        document.page_of(*self.parts(index).first()?)
    }

    /// The text and place of the words `range` in `document`.
    pub(crate) fn text_range(&self, document: &DocumentText, range: Range<usize>) -> TextRange {
        document.range(self.document_words(range))
    }
}
