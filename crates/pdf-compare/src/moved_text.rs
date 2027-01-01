//! Finding text that is in another place.

use std::{
    collections::{HashMap, VecDeque},
    ops::Range,
};

use crate::{
    change::{Change, ComparedTexts},
    vocabulary::WordNumber,
};

/// The fewest words that are recognized elsewhere. Fewer are often the same by chance.
const FEWEST_WORDS: usize = 8;
/// The fewest words that are recognized elsewhere when nothing else changed around them, such as
/// a heading.
const FEWEST_ALONE: usize = 3;
/// How many places are tried for text that occurs several times.
const MOST_PLACES: usize = 8;

/// Words that are in both texts, but not in the same order as the others.
#[derive(Debug, Clone)]
pub(crate) struct MovedWords {
    /// Where they were.
    pub(crate) before: Range<usize>,
    /// Where they are. There are as many.
    pub(crate) after: Range<usize>,
}

/// Changes, divided into moved words and the others.
#[derive(Debug, Default)]
pub(crate) struct DividedChanges {
    /// What is only in one of the texts.
    pub(crate) changes: Vec<Change>,
    /// What is in both.
    pub(crate) moved: Vec<MovedWords>,
}

/// The changed words that are not known to be moved.
struct OpenWords(Vec<bool>);

impl OpenWords {
    /// Marks the words in `ranges` of a text of `length` words.
    fn new(length: usize, ranges: impl Iterator<Item = Range<usize>>) -> Self {
        let mut open = Self(vec![false; length]);
        for range in ranges {
            open.set(range, true);
        }
        open
    }

    /// Marks the words `range` as open or not.
    fn set(&mut self, range: Range<usize>, is_open: bool) {
        if let Some(words) = self.0.get_mut(range) {
            words.fill(is_open);
        }
    }

    /// The number of open words from `start` on.
    fn length_from(&self, start: usize) -> usize {
        let words = self.0.get(start..).unwrap_or_default().iter();
        words.take_while(|is_open| **is_open).count()
    }

    /// The parts of `range` that are open.
    fn parts_of(&self, range: &Range<usize>) -> Vec<Range<usize>> {
        let mut parts = Vec::new();
        let mut start = range.start;
        let words = self.0.get(range.clone()).unwrap_or_default();
        for part in words.chunk_by(|is_open, next| is_open == next) {
            let end = start.saturating_add(part.len());
            if part.first().is_some_and(|is_open| *is_open) {
                parts.push(start..end);
            }
            start = end;
        }
        parts
    }
}

/// Finds moved words among changes.
struct MoveSearch<'a> {
    /// The texts.
    texts: ComparedTexts<'a>,
    /// What is changed in the text before.
    before: OpenWords,
    /// What is changed in the text after.
    after: OpenWords,
}

impl DividedChanges {
    /// Finds the moved words among `changes` between `texts`.
    pub(crate) fn new(texts: ComparedTexts<'_>, changes: &[Change]) -> Self {
        let before = changes.iter().map(|change| change.before.clone());
        let after = changes.iter().map(|change| change.after.clone());
        let mut search = MoveSearch {
            texts,
            before: OpenWords::new(texts.before.sequence.len(), before),
            after: OpenWords::new(texts.after.sequence.len(), after),
        };
        let mut moved = search.moved_alone(changes);
        moved.extend(search.moved_words());
        moved.sort_by_key(|words| words.before.start);
        let mut divided = Self {
            changes: Vec::new(),
            moved,
        };
        for change in changes {
            divided.add_rest(
                &search.before.parts_of(&change.before),
                &search.after.parts_of(&change.after),
                change,
            );
        }
        divided
    }

    /// Adds what is left of `change`, the parts `before` and `after` of its texts.
    fn add_rest(&mut self, before: &[Range<usize>], after: &[Range<usize>], change: &Change) {
        if let ([before], [after]) = (before, after) {
            self.changes.push(Change {
                before: before.clone(),
                after: after.clone(),
            });
            return;
        }
        // Moved words are between the parts, so it is not known which ones belong together.
        self.changes.extend(before.iter().map(|part| Change {
            before: part.clone(),
            after: change.after.start..change.after.start,
        }));
        self.changes.extend(after.iter().map(|part| Change {
            before: change.before.end..change.before.end,
            after: part.clone(),
        }));
    }
}

impl MoveSearch<'_> {
    /// Finds words that are all of what was removed at one place and added at another. They are
    /// then not open anymore.
    fn moved_alone(&mut self, changes: &[Change]) -> Vec<MovedWords> {
        let texts = self.texts;
        let mut added: HashMap<&[WordNumber], VecDeque<&Range<usize>>> = HashMap::new();
        for change in changes.iter().filter(|change| change.before.is_empty()) {
            let words = texts.after.sequence.keys.get(change.after.clone());
            let words = words.filter(|words| words.len() >= FEWEST_ALONE);
            if let Some(words) = words {
                added.entry(words).or_default().push_back(&change.after);
            }
        }
        let mut moved = Vec::new();
        for change in changes.iter().filter(|change| change.after.is_empty()) {
            let words = texts.before.sequence.keys.get(change.before.clone());
            let places = words.and_then(|words| added.get_mut(words));
            let Some(after) = places.and_then(VecDeque::pop_front) else {
                continue;
            };
            if self.equal_length(change.before.start, after.start) == after.len() {
                moved.push(self.close(MovedWords {
                    before: change.before.clone(),
                    after: after.clone(),
                }));
            }
        }
        moved
    }

    /// Marks `moved` as not open anymore.
    fn close(&mut self, moved: MovedWords) -> MovedWords {
        self.before.set(moved.before.clone(), false);
        self.after.set(moved.after.clone(), false);
        moved
    }

    /// Finds the moved words, which are then not open anymore.
    fn moved_words(&mut self) -> Vec<MovedWords> {
        let texts = self.texts;
        let places = self.places_after(&texts.after.sequence.keys);
        let mut moved = Vec::new();
        let mut start = 0_usize;
        while let Some(words) = texts.before.sequence.keys.get(start..) {
            let Some(words) = words.get(..FEWEST_WORDS) else {
                break;
            };
            let places = places.get(words).map(Vec::as_slice).unwrap_or_default();
            let longest = places
                .iter()
                .map(|place| {
                    let length = self.equal_length(start, *place);
                    MovedWords {
                        before: start..start.saturating_add(length),
                        after: *place..place.saturating_add(length),
                    }
                })
                .max_by_key(|found| found.before.len())
                .filter(|found| found.before.len() >= FEWEST_WORDS);
            let Some(found) = longest else {
                start = start.saturating_add(1);
                continue;
            };
            start = found.before.end;
            moved.push(self.close(found));
        }
        moved
    }

    /// Where runs of the open words among `keys`, those of the text after, start.
    fn places_after<'k>(&self, keys: &'k [WordNumber]) -> HashMap<&'k [WordNumber], Vec<usize>> {
        let mut places: HashMap<_, Vec<usize>> = HashMap::new();
        for (start, words) in keys.windows(FEWEST_WORDS).enumerate() {
            let end = start.saturating_add(FEWEST_WORDS);
            let is_open = self.after.0.get(start..end).unwrap_or_default().iter();
            if !is_open.copied().all(|is_open| is_open) {
                continue;
            }
            let places = places.entry(words).or_default();
            if places.len() < MOST_PLACES {
                places.push(start);
            }
        }
        places
    }

    /// The number of open words that are equal from `before` and `after` on.
    fn equal_length(&self, before: usize, after: usize) -> usize {
        let open = self.before.length_from(before);
        let open = open.min(self.after.length_from(after));
        let words = (before..).zip(after..).take(open);
        let texts = &self.texts;
        words
            .take_while(|(word, other)| {
                let sequence = texts.before.sequence;
                sequence.is_same_word(*word, texts.after.sequence, *other)
            })
            .count()
    }
}
