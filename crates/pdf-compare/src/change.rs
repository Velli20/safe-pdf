//! The changes between two texts, from the words they share.

use std::ops::Range;

use crate::{
    anchors::WordPair, document_text::DocumentText, letters::Letters, text_range::TextRange,
    word_sequence::WordSequence,
};

/// The most words between two changes that can be the same by chance.
const MOST_CHANCE_WORDS: usize = 3;

/// The words of a document in the order they are compared, with their places.
#[derive(Clone, Copy)]
pub(crate) struct SequenceText<'a> {
    /// The document.
    pub(crate) document: &'a DocumentText,
    /// Its words in order.
    pub(crate) sequence: &'a WordSequence,
}

/// Two texts to compare.
#[derive(Clone, Copy)]
pub(crate) struct ComparedTexts<'a> {
    /// The text before.
    pub(crate) before: SequenceText<'a>,
    /// The text after.
    pub(crate) after: SequenceText<'a>,
}

/// Words of one text that are in place of those of another. One of the ranges can be empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Change {
    /// The words before.
    pub(crate) before: Range<usize>,
    /// The words after.
    pub(crate) after: Range<usize>,
}

impl Change {
    /// Whether it changes nothing.
    fn is_empty(&self) -> bool {
        self.before.is_empty() && self.after.is_empty()
    }

    /// The number of words of the longer side.
    fn size(&self) -> usize {
        self.before.len().max(self.after.len())
    }

    /// Whether the words between this change and `next` are so few that they are more likely the
    /// same by chance.
    fn is_joined_to(&self, next: &Self) -> bool {
        let before = next.before.start.saturating_sub(self.before.end);
        let after = next.after.start.saturating_sub(self.after.end);
        let between = before.max(after);
        between <= MOST_CHANCE_WORDS && between.saturating_mul(2) <= self.size().min(next.size())
    }

    /// Adds the change to `changes`, together with those that it is joined to.
    fn join_to(mut self, changes: &mut Vec<Self>) {
        while let Some(last) = changes.pop_if(|last| last.is_joined_to(&self)) {
            self.before.start = last.before.start;
            self.after.start = last.after.start;
        }
        changes.push(self);
    }
}

/// A letter of a sequence of words.
#[derive(Clone, Copy)]
struct Letter {
    /// The letter.
    character: char,
    /// The index of its word in the sequence.
    word: usize,
    /// Whether it can be left out: a hyphen at the end of a line.
    is_optional: bool,
}

impl SequenceText<'_> {
    /// The text and place of the words `range`.
    pub(crate) fn text_range(&self, range: Range<usize>) -> TextRange {
        self.sequence.text_range(self.document, range)
    }

    /// The letters of the words `range`.
    fn letters(&self, range: Range<usize>) -> Vec<Letter> {
        let mut letters = Vec::new();
        for word in range {
            for part in self.sequence.parts(word) {
                let Some(found) = self.document.words.get(*part) else {
                    continue;
                };
                let characters = Letters(&found.text).normalized();
                letters.extend(characters.chars().map(|character| Letter {
                    character,
                    word,
                    is_optional: false,
                }));
                if let Some(last) = letters.last_mut()
                    && last.character == '-'
                    && self.document.ends_line(*part)
                {
                    last.is_optional = true;
                }
            }
        }
        letters
    }
}

impl ComparedTexts<'_> {
    /// The changes between the words of `pairs`, which are in order. Words that differ only in the
    /// spaces in them, or in hyphens at the end of a line, are not changed.
    pub(crate) fn changes(&self, pairs: &[WordPair]) -> Vec<Change> {
        let mut changes = Vec::new();
        let mut end = WordPair {
            before: 0,
            after: 0,
        };
        let is_same = |pair: &&WordPair| {
            let WordPair { before, after } = **pair;
            let sequence = self.before.sequence;
            sequence.is_same_word(before, self.after.sequence, after)
        };
        let last = WordPair {
            before: self.before.sequence.len(),
            after: self.after.sequence.len(),
        };
        for pair in pairs.iter().filter(is_same).chain([&last]) {
            let change = self.without_equal_letters(Change {
                before: end.before..pair.before,
                after: end.after..pair.after,
            });
            if !change.is_empty() {
                change.join_to(&mut changes);
            }
            end = WordPair {
                before: pair.before.saturating_add(1),
                after: pair.after.saturating_add(1),
            };
        }
        changes
    }

    /// `change` without the words at both ends that have the same letters.
    fn without_equal_letters(&self, mut change: Change) -> Change {
        if change.before.is_empty() || change.after.is_empty() {
            return change;
        }
        let mut before = self.before.letters(change.before.clone());
        let mut after = self.after.letters(change.after.clone());
        if let Some(last) = last_equal_words(&before, &after) {
            change.before.start = last.before.saturating_add(1);
            change.after.start = last.after.saturating_add(1);
        }
        before.retain(|letter| change.before.contains(&letter.word));
        after.retain(|letter| change.after.contains(&letter.word));
        before.reverse();
        after.reverse();
        if let Some(first) = last_equal_words(&before, &after) {
            change.before.end = first.before;
            change.after.end = first.after;
        }
        change
    }
}

/// The last words up to which both texts have the same letters.
fn last_equal_words(before: &[Letter], after: &[Letter]) -> Option<WordPair> {
    let mut found = None;
    let mut before = LetterReader::new(before);
    let mut after = LetterReader::new(after);
    while before.advance_with(&mut after) {
        if before.is_between_words() != after.is_between_words() {
            // Digits form another number when they are divided differently.
            if before.is_between_digits() || after.is_between_digits() {
                break;
            }
            continue;
        }
        if !before.is_between_words() {
            continue;
        }
        if let (Some(last), Some(other)) = (before.last, after.last) {
            found = Some(WordPair {
                before: last.word,
                after: other.word,
            });
        }
    }
    found
}

/// Goes over letters.
struct LetterReader<'a> {
    /// The letter passed last.
    last: Option<Letter>,
    /// The letters that follow.
    rest: &'a [Letter],
}

impl<'a> LetterReader<'a> {
    /// Starts before the first of `letters`.
    fn new(letters: &'a [Letter]) -> Self {
        Self {
            last: None,
            rest: letters,
        }
    }

    /// Passes the next letter here and in `other`, or an optional one in either. Returns false
    /// when the texts differ, or both end.
    fn advance_with(&mut self, other: &mut Self) -> bool {
        let next = self.rest.first();
        let other_next = other.rest.first();
        let character = |letter: &Letter| letter.character;
        if next.map(character) == other_next.map(character) {
            other.pass();
            return self.pass();
        }
        if next.is_some_and(|next| next.is_optional) {
            return self.pass();
        }
        other_next.is_some_and(|next| next.is_optional) && other.pass()
    }

    /// Passes one letter, if there is one.
    fn pass(&mut self) -> bool {
        let Some((next, rest)) = self.rest.split_first() else {
            return false;
        };
        self.last = Some(*next);
        self.rest = rest;
        true
    }

    /// Whether the last letter ends its word.
    fn is_between_words(&self) -> bool {
        let next = self.rest.first().map(|next| next.word);
        next != self.last.map(|last| last.word)
    }

    /// Whether digits are on both sides.
    fn is_between_digits(&self) -> bool {
        let is_digit = |letter: &Letter| letter.character.is_numeric();
        self.last.as_ref().is_some_and(is_digit) && self.rest.first().is_some_and(is_digit)
    }
}
