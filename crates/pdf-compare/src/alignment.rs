//! Finding the words that two texts share, in the same order.

use std::ops::Range;

use crate::{
    anchors::{Anchors, WordPair},
    edit_path::EditSearch,
    vocabulary::WordNumber,
};

/// The lengths of the runs that are searched for, one after the other, before single edits are.
/// Long ones hardly occur in both texts by chance.
const RUN_LENGTHS: [usize; 4] = [8, 4, 2, 1];
/// How many words a step goes over, unless one search needs more.
const STEP_WORDS: usize = 20_000;

/// Finds the words that two texts share, step by step.
///
/// The longest list of runs that are unique in both texts divides them into gaps, which are then
/// searched for shorter runs. Every length is tried once for each word, so the time is linear
/// apart from sorting. In gaps without unique words, the fewest edits are searched for, within the
/// limits of [`EditSearch`].
#[derive(Debug)]
pub(crate) struct Alignment {
    /// The parts that are not aligned yet.
    gaps: Vec<Gap>,
    /// The words found so far.
    pairs: Vec<WordPair>,
    /// How many words of both texts are in no gap anymore.
    settled: usize,
}

/// Parts of both texts that are between shared words.
#[derive(Debug)]
struct Gap {
    /// The part of the text before.
    before: Range<usize>,
    /// The part of the text after.
    after: Range<usize>,
    /// How many of the [`RUN_LENGTHS`] were tried.
    searches: usize,
}

impl Gap {
    /// The number of words in both parts.
    fn size(&self) -> usize {
        self.before.len().saturating_add(self.after.len())
    }

    /// The words at `pair`, which is relative to the start of both parts.
    fn place(&self, pair: WordPair) -> WordPair {
        WordPair {
            before: self.before.start.saturating_add(pair.before),
            after: self.after.start.saturating_add(pair.after),
        }
    }
}

impl Alignment {
    /// Starts to align texts with these numbers of words.
    pub(crate) fn new(before: usize, after: usize) -> Self {
        Self {
            gaps: vec![Gap {
                before: 0..before,
                after: 0..after,
                searches: 0,
            }],
            pairs: Vec::new(),
            settled: 0,
        }
    }

    /// How many words of both texts are aligned or known to be in one only.
    pub(crate) fn settled(&self) -> usize {
        self.settled
    }

    /// Whether nothing is left to do.
    pub(crate) fn is_finished(&self) -> bool {
        self.gaps.is_empty()
    }

    /// The words that both texts share. Both indices increase.
    pub(crate) fn into_pairs(mut self) -> Vec<WordPair> {
        self.pairs.sort_unstable();
        self.pairs
    }

    /// Does the next part of the work on the texts that it was started for.
    pub(crate) fn step(&mut self, before: &[WordNumber], after: &[WordNumber]) {
        let mut words = 0_usize;
        while words < STEP_WORDS {
            let Some(gap) = self.gaps.pop() else { break };
            words = words.saturating_add(gap.size()).saturating_add(1);
            self.align(gap, before, after);
        }
    }

    /// Finds shared words in `gap`, and adds what is between them as gaps.
    fn align(&mut self, gap: Gap, before: &[WordNumber], after: &[WordNumber]) {
        let gap = self.without_equal_ends(gap, before, after);
        if gap.before.is_empty() || gap.after.is_empty() {
            self.settled = self.settled.saturating_add(gap.size());
            return;
        }
        let before = before.get(gap.before.clone()).unwrap_or_default();
        let after = after.get(gap.after.clone()).unwrap_or_default();
        match RUN_LENGTHS.get(gap.searches) {
            Some(length) => self.add_anchors(&gap, &Anchors::find(before, after, *length)),
            None => self.add_path(&gap, &EditSearch { before, after }),
        }
    }

    /// Adds the words that are equal at both ends of `gap`, and returns what is between them.
    fn without_equal_ends(&mut self, gap: Gap, before: &[WordNumber], after: &[WordNumber]) -> Gap {
        let Gap {
            before: mut before_range,
            after: mut after_range,
            searches,
        } = gap;
        let is_equal = |pair: &WordPair| before.get(pair.before) == after.get(pair.after);
        let pair = |(before, after)| WordPair { before, after };

        let equal = before_range.clone().zip(after_range.clone()).map(pair);
        let found = self.pairs.len();
        self.pairs.extend(equal.take_while(is_equal));
        let start = self.pairs.len().saturating_sub(found);
        before_range.start = before_range.start.saturating_add(start);
        after_range.start = after_range.start.saturating_add(start);

        let equal = before_range.clone().rev().zip(after_range.clone().rev());
        let found = self.pairs.len();
        self.pairs.extend(equal.map(pair).take_while(is_equal));
        let end = self.pairs.len().saturating_sub(found);
        before_range.end = before_range.end.saturating_sub(end);
        after_range.end = after_range.end.saturating_sub(end);

        self.settle_pairs(start.saturating_add(end));
        Gap {
            before: before_range,
            after: after_range,
            searches,
        }
    }

    /// Counts `pairs` words of each text as settled.
    fn settle_pairs(&mut self, pairs: usize) {
        self.settled = self.settled.saturating_add(pairs.saturating_mul(2));
    }

    /// Adds the words of `anchors` in `gap`, and the gaps between them.
    fn add_anchors(&mut self, gap: &Gap, anchors: &Anchors) {
        let searches = gap.searches.saturating_add(1);
        let mut end = gap.place(WordPair {
            before: 0,
            after: 0,
        });
        for covered in anchors.covered() {
            let start = gap.place(covered.start);
            self.gaps.push(Gap {
                before: end.before..start.before,
                after: end.after..start.after,
                searches,
            });
            let found = self.pairs.len();
            self.pairs
                .extend(covered.pairs().map(|pair| gap.place(pair)));
            self.settle_pairs(self.pairs.len().saturating_sub(found));
            end = gap.place(covered.end);
        }
        self.gaps.push(Gap {
            before: end.before..gap.before.end,
            after: end.after..gap.after.end,
            searches,
        });
    }

    /// Adds the words on the path that `search` finds in `gap`, and what is left after its end.
    fn add_path(&mut self, gap: &Gap, search: &EditSearch<'_>) {
        let path = search.find();
        self.pairs
            .extend(path.pairs.into_iter().map(|pair| gap.place(pair)));
        self.settled = self
            .settled
            .saturating_add(path.end.before)
            .saturating_add(path.end.after);
        let end = gap.place(path.end);
        let is_stuck = end.before == gap.before.start && end.after == gap.after.start;
        if !is_stuck {
            self.gaps.push(Gap {
                before: end.before..gap.before.end,
                after: end.after..gap.after.end,
                searches: gap.searches,
            });
        }
    }
}
