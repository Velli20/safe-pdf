//! Words that occur once in both texts.

use std::{collections::HashMap, ops::Range};

use crate::vocabulary::WordNumber;

/// A word of one text and its counterpart in the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct WordPair {
    /// The index in the text before.
    pub(crate) before: usize,
    /// The index in the text after.
    pub(crate) after: usize,
}

/// Runs of words that occur exactly once in each of two texts.
pub(crate) struct Anchors {
    /// The number of words of a run.
    pub(crate) length: usize,
    /// Where they start in both texts. Both indices increase.
    pub(crate) starts: Vec<WordPair>,
}

/// The unique runs of a text, by their words. Those that occur again have no place.
type UniqueRuns<'a> = HashMap<&'a [WordNumber], Option<usize>>;

impl Anchors {
    /// Finds the longest list of runs of `length` words that are in the same order in both texts.
    pub(crate) fn find(before: &[WordNumber], after: &[WordNumber], length: usize) -> Self {
        let after = Self::unique_runs(after, length);
        let unique = Self::unique_runs(before, length);
        let runs = before.windows(length).enumerate();
        let pairs: Vec<WordPair> = runs
            .filter_map(|(start, run)| {
                unique.get(run).copied().flatten()?;
                let after = after.get(run).copied().flatten()?;
                Some(WordPair {
                    before: start,
                    after,
                })
            })
            .collect();
        Self {
            length,
            starts: increasing(&pairs),
        }
    }

    /// The runs of `length` words in `text` with where they start.
    fn unique_runs(text: &[WordNumber], length: usize) -> UniqueRuns<'_> {
        let mut runs = UniqueRuns::with_capacity(text.len());
        for (start, run) in text.windows(length).enumerate() {
            runs.entry(run)
                .and_modify(|place| *place = None)
                .or_insert(Some(start));
        }
        runs
    }

    /// The words that the runs cover, as ranges of both texts without overlaps.
    pub(crate) fn covered(&self) -> Vec<CoveredWords> {
        let mut covered: Vec<CoveredWords> = Vec::new();
        for start in &self.starts {
            let end = WordPair {
                before: start.before.saturating_add(self.length),
                after: start.after.saturating_add(self.length),
            };
            let Some(last) = covered.last_mut() else {
                covered.push(CoveredWords { start: *start, end });
                continue;
            };
            let shift = start.before.saturating_sub(last.start.before);
            if start.after.saturating_sub(last.start.after) == shift
                && start.before <= last.end.before
            {
                last.end = end;
            } else if start.before >= last.end.before && start.after >= last.end.after {
                covered.push(CoveredWords { start: *start, end });
            }
        }
        covered
    }
}

/// Words that are the same in both texts.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CoveredWords {
    /// The first ones.
    pub(crate) start: WordPair,
    /// The end of both ranges, which are equally long.
    pub(crate) end: WordPair,
}

impl CoveredWords {
    /// The words with their counterparts.
    pub(crate) fn pairs(self) -> impl Iterator<Item = WordPair> {
        let before: Range<usize> = self.start.before..self.end.before;
        before
            .zip(self.start.after..self.end.after)
            .map(|(before, after)| WordPair { before, after })
    }
}

/// The longest selection of `pairs`, which are sorted by their index before, whose indices after
/// increase too.
fn increasing(pairs: &[WordPair]) -> Vec<WordPair> {
    /// A pair at the end of a selection.
    struct Link {
        /// The last pair.
        pair: WordPair,
        /// The link before it.
        previous: Option<usize>,
    }
    let mut links: Vec<Link> = Vec::with_capacity(pairs.len());
    // For each length, the selection that ends earliest in the text after.
    let mut ends: Vec<usize> = Vec::new();
    for pair in pairs {
        let is_before = |end: &usize| {
            links
                .get(*end)
                .is_some_and(|end| end.pair.after < pair.after)
        };
        let length = ends.partition_point(is_before);
        let previous = length
            .checked_sub(1)
            .and_then(|last| ends.get(last))
            .copied();
        let link = links.len();
        links.push(Link {
            pair: *pair,
            previous,
        });
        match ends.get_mut(length) {
            Some(end) => *end = link,
            None => ends.push(link),
        }
    }
    let mut selected = Vec::with_capacity(ends.len());
    let mut next = ends.last().copied();
    while let Some(link) = next.and_then(|index| links.get(index)) {
        selected.push(link.pair);
        next = link.previous;
    }
    selected.reverse();
    selected
}
