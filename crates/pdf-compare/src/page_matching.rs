//! Which pages of two documents belong together.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap},
};

use crate::{
    anchors::WordPair,
    change::{ComparedTexts, SequenceText},
    moved_text::DividedChanges,
    page_look::{LookAlignment, PageLook},
};

/// Which part of the words of the page with fewer of them has to be on the other page too, as a
/// divisor.
const SHARED_PART: usize = 5;

/// Which pages of two documents belong together. Pages are zero-based indices.
///
/// Pages belong together when they share the most words, wherever they are, so pages that were
/// moved are found too. A page whose text is new is among both the added and the removed ones.
///
/// Pages without text of their own, such as scans, are matched by the pages next to them.
/// [`match_textless`](Self::match_textless) does better if it is given how they look.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PageMatching {
    /// The pages that belong together, in the order they have in the document before. Each page is
    /// in one pair at most.
    pub pairs: Vec<PagePair>,
    /// The pages that are only in the document before.
    pub removed: Vec<usize>,
    /// The pages that are only in the document after.
    pub added: Vec<usize>,
    /// The pages before that have no text but repeated lines.
    pub textless_before: Vec<usize>,
    /// The pages after that have no text but repeated lines.
    pub textless_after: Vec<usize>,
}

/// Pages that belong together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PagePair {
    /// The page of the document before.
    pub before: usize,
    /// The page of the document after.
    pub after: usize,
}

/// How many words pages have and share.
pub(crate) struct PageCounts {
    /// The number of words that start on each page before.
    before: Vec<usize>,
    /// The number of words that start on each page after.
    after: Vec<usize>,
    /// The number of words that pages share.
    shared: HashMap<PagePair, usize>,
}

impl SequenceText<'_> {
    /// The number of words that start on each page.
    fn page_words(&self) -> Vec<usize> {
        let mut counts = vec![0_usize; self.document.page_count()];
        for word in 0..self.sequence.len() {
            let page = self.sequence.page_of(self.document, word);
            if let Some(count) = page.and_then(|page| counts.get_mut(page)) {
                *count = count.saturating_add(1);
            }
        }
        counts
    }
}

impl PageCounts {
    /// Counts the words of `texts` that are in `pairs` but not changed, or that are moved.
    pub(crate) fn new(
        texts: ComparedTexts<'_>,
        pairs: &[WordPair],
        divided: &DividedChanges,
    ) -> Self {
        let mut counts = Self {
            before: texts.before.page_words(),
            after: texts.after.page_words(),
            shared: HashMap::new(),
        };
        // Changes are in the order of the text, apart from those that are parts of one.
        let mut changed = vec![false; texts.before.sequence.len()];
        for change in &divided.changes {
            if let Some(words) = changed.get_mut(change.before.clone()) {
                words.fill(true);
            }
        }
        for moved in &divided.moved {
            if let Some(words) = changed.get_mut(moved.before.clone()) {
                words.fill(true);
            }
            let words = moved.before.clone().zip(moved.after.clone());
            for (before, after) in words {
                counts.add(texts, WordPair { before, after });
            }
        }
        for pair in pairs {
            if changed.get(pair.before) == Some(&false) {
                counts.add(texts, *pair);
            }
        }
        counts
    }

    /// Counts a word that both texts have.
    fn add(&mut self, texts: ComparedTexts<'_>, pair: WordPair) {
        let ComparedTexts { before, after } = texts;
        let before = before.sequence.page_of(before.document, pair.before);
        let after = after.sequence.page_of(after.document, pair.after);
        if let (Some(before), Some(after)) = (before, after) {
            let count = self.shared.entry(PagePair { before, after }).or_default();
            *count = count.saturating_add(1);
        }
    }

    /// The pages that share enough words, those that share most of them first.
    fn candidates(&self) -> Vec<PagePair> {
        let mut candidates: Vec<_> = self
            .shared
            .iter()
            .filter(|(pair, shared)| {
                let before = self.before.get(pair.before);
                let fewest = before.min(self.after.get(pair.after)).copied();
                shared.saturating_mul(SHARED_PART) >= fewest.unwrap_or_default()
            })
            .collect();
        candidates.sort_by_key(|(pair, shared)| (Reverse(**shared), **pair));
        candidates.into_iter().map(|(pair, _)| *pair).collect()
    }
}

/// Pairs of pages, found by the page of either document.
#[derive(Default)]
struct PairIndex {
    /// The pages after by those before.
    after: BTreeMap<usize, usize>,
    /// The pages before by those after.
    before: BTreeMap<usize, usize>,
}

impl PairIndex {
    /// Adds `pair`, unless one of its pages has another one already.
    fn add(&mut self, pair: PagePair) {
        let is_known =
            self.after.contains_key(&pair.before) || self.before.contains_key(&pair.after);
        if !is_known {
            self.after.insert(pair.before, pair.after);
            self.before.insert(pair.after, pair.before);
        }
    }

    /// The pairs, in the order of the document before.
    fn pairs(&self) -> Vec<PagePair> {
        let pairs = self.after.iter();
        pairs
            .map(|(before, after)| PagePair {
                before: *before,
                after: *after,
            })
            .collect()
    }

    /// Pairs pages without text that follow, or else precede, pages that belong together.
    fn add_neighbors(&mut self, textless_before: &[usize], textless_after: &[usize]) {
        for before in textless_before {
            let after = match before.checked_sub(1) {
                Some(previous) => self
                    .after
                    .get(&previous)
                    .map(|after| after.saturating_add(1)),
                None => Some(0),
            };
            self.add_textless(*before, after, textless_after);
        }
        for before in textless_before.iter().rev() {
            let next = self.after.get(&before.saturating_add(1));
            let after = next.and_then(|after| after.checked_sub(1));
            self.add_textless(*before, after, textless_after);
        }
    }

    /// Pairs the page `before` with `after`, if that is one of those without text.
    fn add_textless(&mut self, before: usize, after: Option<usize>, textless_after: &[usize]) {
        let Some(after) = after else { return };
        if textless_after.binary_search(&after).is_ok() {
            self.add(PagePair { before, after });
        }
    }
}

impl PageMatching {
    /// Matches the pages whose words are counted in `counts`.
    pub(crate) fn new(counts: PageCounts) -> Self {
        let textless = |words: &[usize]| {
            let pages = words.iter().enumerate();
            let textless = pages.filter(|(_, words)| **words == 0);
            textless.map(|(page, _)| page).collect::<Vec<_>>()
        };
        let mut matching = Self {
            pairs: Vec::new(),
            removed: (0..counts.before.len()).collect(),
            added: (0..counts.after.len()).collect(),
            textless_before: textless(&counts.before),
            textless_after: textless(&counts.after),
        };
        let mut index = PairIndex::default();
        for pair in counts.candidates() {
            index.add(pair);
        }
        index.add_neighbors(&matching.textless_before, &matching.textless_after);
        matching.set_pairs(&index);
        matching
    }

    /// Matches the pages without text again, by how they look. `before` and `after` are the looks
    /// of [`Self::textless_before`] and [`Self::textless_after`], in the same order.
    ///
    /// Time and memory grow with the product of the numbers of pages. When that is over 250,000,
    /// nothing changes.
    pub fn match_textless(&mut self, before: &[PageLook], after: &[PageLook]) {
        let Some(alignment) = LookAlignment::new(before, after) else {
            return;
        };
        let mut index = PairIndex::default();
        for pair in &self.pairs {
            if self.textless_before.binary_search(&pair.before).is_err() {
                index.add(*pair);
            }
        }
        for pair in alignment.pairs() {
            let before = self.textless_before.get(pair.before);
            let after = self.textless_after.get(pair.after);
            if let (Some(before), Some(after)) = (before, after) {
                index.add(PagePair {
                    before: *before,
                    after: *after,
                });
            }
        }
        self.set_pairs(&index);
    }

    /// Uses the pairs of `index` instead of the present ones.
    fn set_pairs(&mut self, index: &PairIndex) {
        let paired = self.pairs.iter();
        self.removed.extend(paired.clone().map(|pair| pair.before));
        self.added.extend(paired.map(|pair| pair.after));
        self.removed.retain(|page| !index.after.contains_key(page));
        self.added.retain(|page| !index.before.contains_key(page));
        self.removed.sort_unstable();
        self.added.sort_unstable();
        self.pairs = index.pairs();
    }

    /// Whether a page without text is only in one of the documents. Such a page was not left over
    /// by text that continues on more or fewer pages.
    #[must_use]
    pub fn has_unmatched_textless(&self) -> bool {
        let is_among = |pages: &[usize], textless: &[usize]| {
            let mut pages = pages.iter();
            pages.any(|page| textless.binary_search(page).is_ok())
        };
        is_among(&self.removed, &self.textless_before)
            || is_among(&self.added, &self.textless_after)
    }
}
