//! Comparing the text of documents, step by step.

use crate::{
    alignment::Alignment,
    anchors::WordPair,
    change::{ComparedTexts, SequenceText},
    document_text::DocumentText,
    moved_text::DividedChanges,
    page_matching::{PageCounts, PageMatching},
    repeated_lines::{DividedLines, RepeatedLines},
    text_difference::{DocumentDifferences, MovedText, TextDifference},
    vocabulary::Vocabulary,
    word_sequence::WordSequence,
};

/// Compares the text of two documents, step by step.
///
/// ```
/// use pdf_compare::{DocumentText, TextComparison};
///
/// // `DocumentText::add_page` adds the text of each page.
/// let mut comparison = TextComparison::new(DocumentText::default(), DocumentText::default());
/// while !comparison.is_finished() {
///     comparison.step();
///     println!("{:.0} %", 100.0 * comparison.progress());
/// }
/// assert!(comparison.into_differences().is_same_text());
/// ```
pub struct TextComparison {
    /// The document before.
    before: DocumentText,
    /// The document after.
    after: DocumentText,
    /// What is to be done next.
    stage: Stage,
}

/// The parts of the work.
enum Stage {
    /// Finding what to compare.
    Start,
    /// Finding the words that the texts share.
    Align(Vec<Stream>),
    /// Nothing is left to do.
    Finished(DocumentDifferences),
}

/// Text that is compared on its own.
struct Stream {
    /// The words before.
    before: WordSequence,
    /// The words after.
    after: WordSequence,
    /// The words that both share.
    alignment: Alignment,
    /// Whether they are those of repeated lines.
    is_repeated: bool,
}

impl Stream {
    /// Starts to compare two sequences.
    fn new(before: WordSequence, after: WordSequence, is_repeated: bool) -> Self {
        let alignment = Alignment::new(before.len(), after.len());
        Self {
            before,
            after,
            alignment,
            is_repeated,
        }
    }

    /// The number of words in both sequences.
    fn size(&self) -> usize {
        self.before.len().saturating_add(self.after.len())
    }
}

impl TextComparison {
    /// Prepares to compare `before` with `after`, without doing any work yet.
    #[must_use]
    pub fn new(before: DocumentText, after: DocumentText) -> Self {
        Self {
            before,
            after,
            stage: Stage::Start,
        }
    }

    /// Whether nothing is left to do.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        matches!(self.stage, Stage::Finished(_))
    }

    /// How much of the work is done, from 0 to 1. It never decreases.
    #[must_use]
    pub fn progress(&self) -> f32 {
        let streams = match &self.stage {
            Stage::Start => return 0.0,
            Stage::Finished(_) => return 1.0,
            Stage::Align(streams) => streams,
        };
        let settled = streams.iter().map(|stream| stream.alignment.settled());
        let size: usize = streams.iter().map(Stream::size).sum();
        // Thousandths are exact in the result.
        let share = settled.sum::<usize>().saturating_mul(1000);
        let thousandths = share.checked_div(size).unwrap_or(1000).min(1000);
        u16::try_from(thousandths).map_or(1.0, f32::from) / 1000.0
    }

    /// Does the next part of the work. It does nothing when the comparison is finished.
    pub fn step(&mut self) {
        match &mut self.stage {
            Stage::Start => self.stage = Stage::Align(self.streams()),
            Stage::Align(streams) => {
                let mut streams_left = streams.iter_mut();
                match streams_left.find(|stream| !stream.alignment.is_finished()) {
                    Some(stream) => {
                        let keys = &stream.before.keys;
                        stream.alignment.step(keys, &stream.after.keys);
                    }
                    None => {
                        let streams = std::mem::take(streams);
                        self.stage = Stage::Finished(self.differences(streams));
                    }
                }
            }
            Stage::Finished(_) => {}
        }
    }

    /// Does what is left of the work, and returns the differences.
    #[must_use]
    pub fn into_differences(mut self) -> DocumentDifferences {
        loop {
            match self.stage {
                Stage::Finished(differences) => return differences,
                _ => self.step(),
            }
        }
    }

    /// Divides the text of both documents into what is compared on its own.
    fn streams(&self) -> Vec<Stream> {
        let mut repeated = RepeatedLines::default();
        repeated.learn(&self.before);
        repeated.learn(&self.after);
        let before = repeated.divide(&self.before);
        let after = repeated.divide(&self.after);

        let mut vocabulary = Vocabulary::default();
        let running =
            |document: &DocumentText, lines: &DividedLines<'_>, vocabulary: &mut Vocabulary| {
                WordSequence::of_lines(document, &lines.running, vocabulary)
            };
        let running = Stream::new(
            running(&self.before, &before, &mut vocabulary),
            running(&self.after, &after, &mut vocabulary),
            false,
        );
        let repeated = Stream::new(
            before.repeated_words(&self.before, &mut vocabulary),
            after.repeated_words(&self.after, &mut vocabulary),
            true,
        );
        vec![running, repeated]
    }

    /// The differences between the words that `streams` do not share.
    fn differences(&self, streams: Vec<Stream>) -> DocumentDifferences {
        let mut differences = DocumentDifferences::default();
        for stream in streams {
            let pairs = stream.alignment.into_pairs();
            let texts = ComparedTexts {
                before: SequenceText {
                    document: &self.before,
                    sequence: &stream.before,
                },
                after: SequenceText {
                    document: &self.after,
                    sequence: &stream.after,
                },
            };
            let divided = differences.add(texts, &pairs, stream.is_repeated);
            if !stream.is_repeated {
                let counts = PageCounts::new(texts, &pairs, &divided);
                differences.pages = PageMatching::new(counts);
            }
        }
        differences
    }
}

impl DocumentDifferences {
    /// Adds the differences between `texts`, which share the words of `pairs`, and returns which
    /// words they are.
    fn add(
        &mut self,
        texts: ComparedTexts<'_>,
        pairs: &[WordPair],
        is_repeated: bool,
    ) -> DividedChanges {
        let divided = DividedChanges::new(texts, &texts.changes(pairs));
        let changes = divided.changes.iter().map(|change| TextDifference {
            before: texts.before.text_range(change.before.clone()),
            after: texts.after.text_range(change.after.clone()),
            is_repeated,
        });
        self.text.extend(changes);
        let moved = divided.moved.iter().map(|moved| MovedText {
            before: texts.before.text_range(moved.before.clone()),
            after: texts.after.text_range(moved.after.clone()),
        });
        // The order in which different repeated lines first occur says nothing.
        self.moved.extend(moved.filter(|_| !is_repeated));
        divided
    }
}
