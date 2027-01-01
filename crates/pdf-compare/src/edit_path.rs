//! The fewest changes between two short texts.

use crate::{anchors::WordPair, vocabulary::WordNumber};

/// The most words that are added and removed on a path. It bounds the time for each word that a
/// path passes, and the memory.
const MOST_EDITS: usize = 256;

/// The words that stay when one text is changed to another with few edits.
///
/// Paths are extended by one added or removed word at a time, and each goes as far as the words
/// are equal. After [`MOST_EDITS`], the path that got farthest is kept, and the caller continues
/// from its end.
pub(crate) struct EditPath {
    /// The words that stay, from the last to the first.
    pub(crate) pairs: Vec<WordPair>,
    /// Where the path ends in both texts.
    pub(crate) end: WordPair,
}

/// Where paths with the same number of edits end. The one at index `i` has removed `i` words more
/// or less than the first, which only added words. `None` for those that would leave the texts.
type PathEnds = Vec<Option<WordPair>>;

/// Two texts to find a path between.
pub(crate) struct EditSearch<'a> {
    /// The text before.
    pub(crate) before: &'a [WordNumber],
    /// The text after.
    pub(crate) after: &'a [WordNumber],
}

impl EditSearch<'_> {
    /// Finds the path.
    pub(crate) fn find(&self) -> EditPath {
        let start = WordPair {
            before: 0,
            after: 0,
        };
        let mut rounds: Vec<PathEnds> = vec![vec![Some(self.along_equal_words(start))]];
        loop {
            let ends = rounds.last().map(Vec::as_slice).unwrap_or_default();
            let reached = |end: &WordPair| end.before.saturating_add(end.after);
            let farthest = ends
                .iter()
                .enumerate()
                .filter_map(|(index, end)| Some((index, (*end)?)))
                .max_by_key(|(_, end)| reached(end));
            let Some((index, end)) = farthest else {
                return EditPath {
                    pairs: Vec::new(),
                    end: start,
                };
            };
            let is_complete = end.before == self.before.len() && end.after == self.after.len();
            if is_complete || rounds.len() > MOST_EDITS {
                return EditPath {
                    pairs: self.trace(&rounds, index),
                    end,
                };
            }
            let next = (0..=ends.len())
                .map(|index| {
                    let entry = self.after_edit(ends, index)?;
                    Some(self.along_equal_words(entry))
                })
                .collect();
            rounds.push(next);
        }
    }

    /// Where the path at `index` of the next round continues after one more edit from `ends`.
    fn after_edit(&self, ends: &[Option<WordPair>], index: usize) -> Option<WordPair> {
        let removed = index
            .checked_sub(1)
            .and_then(|index| ends.get(index).copied().flatten())
            .filter(|end| end.before < self.before.len())
            .map(|end| WordPair {
                before: end.before.saturating_add(1),
                after: end.after,
            });
        let added = ends
            .get(index)
            .copied()
            .flatten()
            .filter(|end| end.after < self.after.len())
            .map(|end| WordPair {
                before: end.before,
                after: end.after.saturating_add(1),
            });
        // Both have the same distance between the indices, so either one is farther in both.
        removed.max(added)
    }

    /// Continues from `start` as long as the words are equal.
    fn along_equal_words(&self, start: WordPair) -> WordPair {
        let before = self.before.get(start.before..).unwrap_or_default();
        let after = self.after.get(start.after..).unwrap_or_default();
        let mut words = before.iter().zip(after);
        let length = words
            .by_ref()
            .take_while(|(word, other)| word == other)
            .count();
        WordPair {
            before: start.before.saturating_add(length),
            after: start.after.saturating_add(length),
        }
    }

    /// The equal words on the path that ends at `index` of the last of `rounds`.
    fn trace(&self, rounds: &[PathEnds], index: usize) -> Vec<WordPair> {
        let mut pairs = Vec::new();
        let mut index = index;
        for (round, ends) in rounds.iter().enumerate().rev() {
            let Some(end) = ends.get(index).copied().flatten() else {
                break;
            };
            let previous = round.checked_sub(1).and_then(|round| rounds.get(round));
            let entry = previous.map_or(
                Some(WordPair {
                    before: 0,
                    after: 0,
                }),
                |previous| self.after_edit(previous, index),
            );
            let Some(entry) = entry else { break };
            let equal = (entry.before..end.before).zip(entry.after..end.after);
            pairs.extend(
                equal
                    .rev()
                    .map(|(before, after)| WordPair { before, after }),
            );

            // The word before the entry was removed, unless the path came from the same index.
            let came_from_removal = previous.is_some_and(|previous| {
                let from = index.checked_sub(1).and_then(|index| previous.get(index));
                let from = from.copied().flatten();
                from.is_some_and(|from| {
                    from.after == entry.after && from.before.saturating_add(1) == entry.before
                })
            });
            if came_from_removal {
                index = index.saturating_sub(1);
            }
        }
        pairs
    }
}
