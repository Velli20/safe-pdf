//! Lines in the margins that repeat on several pages.

use std::collections::{HashMap, HashSet};

use pdf_graphics::point::Point;

use crate::{
    document_text::DocumentText, letters::Letters, vocabulary::Vocabulary,
    word_sequence::WordSequence,
};

/// How many rows at the top and at the bottom of a page can be repeated ones.
const MOST_ROWS: usize = 4;
/// How far apart the pages can be on which a line repeats. Left and right pages can differ.
const PAGE_DISTANCE: usize = 2;
/// How far apart the baselines of a repeated line can be, in points. It is also the distance
/// within which lines are on one row.
const HEIGHT_TOLERANCE: f32 = 2.0;
/// How many numbers of a line are tried as the number of the page.
const MOST_NUMBERS: usize = 4;
/// Stands for the number of the page. It cannot be shown.
const PAGE_NUMBER: char = '\0';
/// Stands for the number of pages beside the number of the page.
const PAGE_COUNT: char = '\u{1}';

/// Which end of a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum PageEnd {
    /// The top, as the text stands.
    Top,
    /// The bottom.
    Bottom,
}

/// What repeated lines have in common.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct LineLabel {
    /// The words, divided by single spaces, with [`PAGE_NUMBER`] instead of the page number
    /// and [`PAGE_COUNT`] instead of the number of pages.
    text: String,
    /// How much larger the page number is than the index of the page; `None` without one.
    numbering: Option<i64>,
    /// Where the line is.
    end: PageEnd,
}

/// Where a line with some label was last.
struct Sighting {
    /// The index of the page.
    page: usize,
    /// How high it is.
    height: f32,
}

/// A line near the end of a page.
struct EndLine {
    /// Its index in the document.
    line: usize,
    /// How high it is, in the direction that the text stands in.
    height: f32,
    /// How it can be recognized on other pages.
    labels: Vec<LineLabel>,
}

/// The lines that repeat.
#[derive(Default)]
pub(crate) struct RepeatedLines {
    /// The labels of those lines in any of the documents.
    labels: HashSet<LineLabel>,
}

/// The lines of a document, divided into those that repeat and the others.
#[derive(Default)]
pub(crate) struct DividedLines<'a> {
    /// The indices of the lines that do not repeat.
    pub(crate) running: Vec<usize>,
    /// The different lines that repeat, where they first occur.
    repeated: Vec<RepeatedLine<'a>>,
}

/// A line that repeats.
struct RepeatedLine<'a> {
    /// Its index in the document.
    line: usize,
    /// Its words, divided by single spaces, without the page number.
    text: &'a str,
}

impl RepeatedLines {
    /// Finds the lines that repeat on nearby pages of `document`.
    pub(crate) fn learn(&mut self, document: &DocumentText) {
        let mut seen: HashMap<LineLabel, Sighting> = HashMap::new();
        for page in 0..document.pages.len() {
            let ends = document.page_ends(page).into_iter();
            for line in ends.flat_map(|end| end.rows).flatten() {
                let height = line.height;
                for label in line.labels {
                    let before = seen.insert(label.clone(), Sighting { page, height });
                    if before.is_some_and(|before| before.is_repeated_at(page, height)) {
                        self.labels.insert(label);
                    }
                }
            }
        }
    }

    /// Divides the lines of `document`.
    pub(crate) fn divide(&self, document: &DocumentText) -> DividedLines<'_> {
        let mut divided = DividedLines::default();
        let mut known: HashSet<&str> = HashSet::new();
        for (page, lines) in document.pages.iter().enumerate() {
            let ends = document.page_ends(page);
            let repeated: Vec<_> = ends.iter().flat_map(|end| self.repeated_in(end)).collect();
            let found: HashSet<usize> = repeated.iter().map(|found| found.line).collect();
            let new = repeated.into_iter();
            divided
                .repeated
                .extend(new.filter(|found| known.insert(found.text)));
            let running = lines.clone().filter(|line| !found.contains(line));
            divided.running.extend(running);
        }
        divided
    }

    /// The lines of `end` that repeat. What is farther in than a row without any belongs to the
    /// text.
    fn repeated_in(&self, end: &PageEndRows) -> Vec<RepeatedLine<'_>> {
        let repeated = |line: &EndLine| {
            let mut labels = line.labels.iter();
            let label = labels.find_map(|label| self.labels.get(label))?;
            Some(RepeatedLine {
                line: line.line,
                text: &label.text,
            })
        };
        let rows = end.rows.iter();
        rows.map(|row| row.iter().filter_map(repeated).collect::<Vec<_>>())
            .take_while(|repeated| !repeated.is_empty())
            .flatten()
            .collect()
    }
}

impl DividedLines<'_> {
    /// The words of the repeated lines of `document`.
    pub(crate) fn repeated_words(
        &self,
        document: &DocumentText,
        vocabulary: &mut Vocabulary,
    ) -> WordSequence {
        let mut words = WordSequence::default();
        for line in &self.repeated {
            words.add_line(document, line.line, line.text, vocabulary);
        }
        words
    }
}

impl Sighting {
    /// Whether a line on `page` at `height` repeats this one.
    fn is_repeated_at(&self, page: usize, height: f32) -> bool {
        let distance = page.saturating_sub(self.page);
        let is_near = (1..=PAGE_DISTANCE).contains(&distance);
        is_near && (height - self.height).abs() <= HEIGHT_TOLERANCE
    }
}

/// The outermost rows at one end of a page.
struct PageEndRows {
    /// The lines of each row, from the outermost row to the inner ones.
    rows: Vec<Vec<EndLine>>,
}

/// A line and how high it is on its page.
#[derive(Clone, Copy)]
struct LineHeight {
    /// The index of the line in the document.
    line: usize,
    /// The distance in the direction that the text stands in.
    height: f32,
}

impl DocumentText {
    /// The rows at the top and at the bottom of the page at `index`. Only lines that stand like
    /// the longest one are among them.
    fn page_ends(&self, index: usize) -> Vec<PageEndRows> {
        let lines = self.pages.get(index).cloned().unwrap_or_default();
        let standing: Vec<_> = lines.filter_map(|line| self.standing_line(line)).collect();
        let Some(longest) = standing.iter().max_by_key(|line| line.word_count) else {
            return Vec::new();
        };
        let mut heights: Vec<_> = standing
            .iter()
            .filter(|line| line.is_parallel_to(longest))
            .map(|line| LineHeight {
                line: line.line,
                height: line.start.x * longest.up.x + line.start.y * longest.up.y,
            })
            .collect();
        heights.sort_by(|line, next| next.height.total_cmp(&line.height));
        let top = self.end_rows(index, PageEnd::Top, heights.iter().copied());
        let bottom = self.end_rows(index, PageEnd::Bottom, heights.iter().rev().copied());
        vec![top, bottom]
    }

    /// The first rows that `lines`, sorted by their height, form at `end` of `page`.
    fn end_rows(
        &self,
        page: usize,
        end: PageEnd,
        lines: impl Iterator<Item = LineHeight>,
    ) -> PageEndRows {
        let mut rows: Vec<Vec<EndLine>> = Vec::new();
        for LineHeight { line, height } in lines {
            let first = rows.last().and_then(|row| row.first());
            let continues_row =
                first.is_some_and(|first| (first.height - height).abs() <= HEIGHT_TOLERANCE);
            if !continues_row {
                if rows.len() == MOST_ROWS {
                    break;
                }
                rows.push(Vec::new());
            }
            let found = EndLine {
                line,
                height,
                labels: self.labels(line, page, end),
            };
            if let Some(row) = rows.last_mut() {
                row.push(found);
            }
        }
        // Lines of one row can differ slightly in height, but are read in the order drawn.
        for row in &mut rows {
            row.sort_by_key(|line| line.line);
        }
        PageEndRows { rows }
    }

    /// How the line with this `index` stands; `None` when it has no extent.
    fn standing_line(&self, index: usize) -> Option<StandingLine> {
        let words = self.words_of(self.lines.get(index)?);
        let [start, _, _, above] = words.first()?.quads.first()?.corners;
        let height = (above.x - start.x).hypot(above.y - start.y);
        (height > 0.0).then(|| StandingLine {
            line: index,
            word_count: words.len(),
            start,
            up: Point::new((above.x - start.x) / height, (above.y - start.y) / height),
        })
    }

    /// The labels that the line at `index`, at `end` of `page`, can have: one with all of its
    /// numbers, and others with one of them as the number of the page.
    fn labels(&self, index: usize, page: usize, end: PageEnd) -> Vec<LineLabel> {
        let words = self.lines.get(index).map(|line| self.words_of(line));
        let words = words.unwrap_or_default().iter();
        let words: Vec<_> = words.map(|word| Letters(&word.text).normalized()).collect();
        let text = words.join(" ");
        let characters: Vec<char> = text.chars().collect();
        let parts =
            characters.chunk_by(|found, next| found.is_ascii_digit() == next.is_ascii_digit());
        let parts: Vec<String> = parts.map(|part| part.iter().collect()).collect();
        let mut labels = Vec::new();
        let numbers = parts.iter().enumerate();
        let numbers = numbers.filter_map(|(index, part)| Some((index, part.parse::<u32>().ok()?)));
        for (number, value) in numbers.take(MOST_NUMBERS) {
            let Ok(page) = i64::try_from(page) else {
                continue;
            };
            let count = self.page_count().to_string();
            let mut text = String::new();
            for (index, part) in parts.iter().enumerate() {
                if index == number {
                    text.push(PAGE_NUMBER);
                } else if *part == count {
                    text.push(PAGE_COUNT);
                } else {
                    text.push_str(part);
                }
            }
            labels.push(LineLabel {
                text,
                numbering: Some(i64::from(value).saturating_sub(page)),
                end,
            });
        }
        labels.push(LineLabel {
            text,
            numbering: None,
            end,
        });
        labels
    }
}

/// How a line stands on its page.
struct StandingLine {
    /// The index of the line in the document.
    line: usize,
    /// The number of its words.
    word_count: usize,
    /// Where it starts.
    start: Point,
    /// The direction from the baseline to the top of the letters, with length one.
    up: Point,
}

impl StandingLine {
    /// Whether `other` runs in the same direction.
    fn is_parallel_to(&self, other: &Self) -> bool {
        self.up.x * other.up.x + self.up.y * other.up.y > 0.999
    }
}
