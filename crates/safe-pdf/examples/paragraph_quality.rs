//! Measures how well paragraphs of real documents keep their look when they are edited.
//!
//! ```sh
//! cargo run --release -p safe-pdf --example paragraph_quality -- documents/
//! ```
//!
//! For paragraphs of several rows, a word is doubled and then removed again. The first edit shows
//! whether the new word gets the font of the text, justified rows stay justified, and the rest of
//! the page and its tags stay as they were. After the second one, each row should be where it was
//! before both. Nothing is written, and the same files always give the same numbers.

use std::{
    collections::BTreeMap,
    env,
    error::Error,
    fmt, fs, io,
    ops::Range,
    path::{Path, PathBuf},
};

use pdf_content_stream_operators::variants::PdfOperatorVariant as Operator;
use safe_pdf::{
    Document, Editor,
    graphics::TextAlignment,
    page_content::{PageContent, PageObjectId, ParagraphId, ParagraphText, TextParagraph},
    writer::ParagraphReplacement,
};

/// How far text can move without counting as moved, in points.
const TOLERANCE: f32 = 0.1;
/// The fewest letters of the word that is doubled.
const SHORTEST_WORD: usize = 3;

fn main() -> Result<(), Box<dyn Error>> {
    let options = Options::parse(env::args().skip(1))?;
    let mut files = Vec::new();
    for path in &options.paths {
        collect_files(path, &mut files)?;
    }
    let mut total = Quality::default();
    for file in &files {
        let quality = Quality::of_file(file, &options);
        if options.lists_files {
            println!("{}\n{quality}", file.display());
        }
        total.add(quality);
    }
    println!("{} files\n{total}", files.len());
    Ok(())
}

/// Adds the PDF files at `path` and below it to `files`, in the order of their names.
fn collect_files(path: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    if !path.is_dir() {
        files.push(path.to_path_buf());
        return Ok(());
    }
    let entries = fs::read_dir(path)?.map(|entry| entry.map(|entry| entry.path()));
    let mut entries = entries.collect::<io::Result<Vec<_>>>()?;
    entries.sort();
    for entry in entries {
        let extension = entry.extension();
        let is_pdf = extension.is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"));
        if is_pdf || entry.is_dir() {
            collect_files(&entry, files)?;
        }
    }
    Ok(())
}

/// What to measure.
struct Options {
    /// The files, and the folders with them.
    paths: Vec<PathBuf>,
    /// How many pages of each file are read.
    pages: usize,
    /// How many paragraphs of each page are edited.
    paragraphs: usize,
    /// Whether the numbers of each file are printed too.
    lists_files: bool,
}

impl Options {
    /// Reads the arguments of the program.
    fn parse(mut arguments: impl Iterator<Item = String>) -> Result<Self, Box<dyn Error>> {
        let mut options = Self {
            paths: Vec::new(),
            pages: 5,
            paragraphs: 5,
            lists_files: false,
        };
        while let Some(argument) = arguments.next() {
            let mut number = || {
                arguments
                    .next()
                    .ok_or("missing number")?
                    .parse::<usize>()
                    .map_err(Box::<dyn Error>::from)
            };
            match argument.as_str() {
                "--pages" => options.pages = number()?,
                "--paragraphs" => options.paragraphs = number()?,
                "--files" => options.lists_files = true,
                _ => options.paths.push(argument.into()),
            }
        }
        if options.paths.is_empty() {
            let usage = "usage: paragraph_quality <file or folder>... [--pages N] [--paragraphs N] [--files]";
            return Err(usage.into());
        }
        Ok(options)
    }
}

/// How many of the things that were checked are as they should be.
#[derive(Default)]
struct Share {
    /// Those that are.
    good: usize,
    /// All of them.
    all: usize,
}

impl Share {
    /// Counts one more.
    fn count(&mut self, is_good: bool) {
        self.good = self.good.saturating_add(usize::from(is_good));
        self.all = self.all.saturating_add(1);
    }

    /// Counts those of `other` too.
    fn add(&mut self, other: &Self) {
        self.good = self.good.saturating_add(other.good);
        self.all = self.all.saturating_add(other.all);
    }
}

impl fmt::Display for Share {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let permille = self.good.saturating_mul(1000).checked_div(self.all);
        write!(formatter, "{} of {}", self.good, self.all)?;
        if let Some(permille) = permille {
            let percent = permille.div_euclid(10);
            write!(formatter, " ({percent}.{}%)", permille.rem_euclid(10))?;
        }
        Ok(())
    }
}

/// What was measured.
#[derive(Default)]
struct Quality {
    /// Files that can be opened.
    opened: Share,
    /// Pages that can be read.
    pages: Share,
    /// Paragraphs of several rows that a word can be doubled in.
    edited: Share,
    /// Why others could not be edited, with how many there were.
    refusals: BTreeMap<String, usize>,
    /// New words in the font of the text around them.
    same_font: Share,
    /// Justified rows that still end where all do.
    justified: Share,
    /// Edits after which all other text of the page is where it was.
    others_kept: Share,
    /// Edits on tagged pages after which each tag has the same text, apart from the new word.
    tags_kept: Share,
    /// Edited paragraphs that are found as one paragraph again.
    found_again: Share,
    /// Paragraphs with the same rows as before both edits.
    same_rows: Share,
    /// Those whose rows are also in the same places.
    same_places: Share,
}

impl Quality {
    /// Measures the file at `path`.
    fn of_file(path: &Path, options: &Options) -> Self {
        let mut quality = Self::default();
        let bytes = fs::read(path).unwrap_or_default();
        let document = Document::open(bytes);
        quality.opened.count(document.is_ok());
        let Ok(document) = document else {
            return quality;
        };
        let pages = document.page_count().min(options.pages);
        let mut editor = document.edit();
        for page in 0..pages {
            let content = editor.page_content(page);
            quality.pages.count(content.is_ok());
            if let Ok(content) = content {
                quality.measure_page(&mut editor, page, &content, options.paragraphs);
            }
        }
        quality
    }

    /// Edits up to `limit` paragraphs of `content`, which is that of the page at `page`.
    fn measure_page(
        &mut self,
        editor: &mut Editor,
        page: usize,
        content: &PageContent,
        limit: usize,
    ) {
        let columns = content.text_columns().into_iter().enumerate();
        let paragraphs = columns.flat_map(|(column, found)| {
            let paragraphs = found.paragraphs.into_iter().enumerate();
            paragraphs.map(move |(index, paragraph)| FoundParagraph {
                id: ParagraphId { column, index },
                paragraph,
            })
        });
        let samples = paragraphs.filter_map(|found| Sample::new(content, found));
        for sample in samples.take(limit) {
            let original = editor.document_editor().clone();
            if let Err(error) = self.measure(editor, page, content, &sample) {
                let count = self.refusals.entry(error.to_string()).or_default();
                *count = count.saturating_add(1);
            }
            *editor.document_editor() = original;
        }
    }

    /// Doubles the word of `sample`, which is in `content`, and removes it again.
    fn measure(
        &mut self,
        editor: &mut Editor,
        page: usize,
        content: &PageContent,
        sample: &Sample,
    ) -> Result<(), safe_pdf::Error> {
        let inserted = sample.edit(editor, page, sample.found.id, sample.doubled());
        self.edited.count(inserted.is_ok());
        inserted?;
        let changed = editor.page_content(page)?;
        self.others_kept
            .count(sample.other_text(content).is_within(&changed.placed_text()));
        let tags = content.tagged_text();
        if !tags.is_empty() {
            let is_kept = tags.gains_only(&changed.tagged_text(), &sample.word);
            self.tags_kept.count(is_kept);
        }

        let new = sample.find_in(&changed);
        self.found_again.count(new.is_some());
        let Some(new) = new else {
            return Ok(());
        };
        let Some(added) = sample.added_word(&new.text) else {
            return Ok(());
        };
        let is_same = new.font_family(&changed, added.end.saturating_sub(1))
            == new.font_family(&changed, added.start.saturating_sub(1));
        self.same_font.count(is_same);
        if sample.found.paragraph.alignment == Some(TextAlignment::Justify) {
            self.count_justified(&sample.text, &new.text);
        }

        let removal = ParagraphReplacement {
            characters: added,
            text: String::new(),
        };
        sample.edit(editor, page, new.id, removal)?;
        let restored = editor.page_content(page)?;
        let restored = sample.find_original_in(&restored);
        let has_same_rows = restored
            .as_ref()
            .is_some_and(|restored| sample.text.has_rows_of(&restored.text));
        self.same_rows.count(has_same_rows);
        let is_in_place = restored.is_some_and(|new| sample.text.is_where(&new.text));
        self.same_places.count(has_same_rows && is_in_place);
        Ok(())
    }

    /// Counts the rows of `new` but the last that fill the width of `before`.
    fn count_justified(&mut self, before: &ParagraphText, new: &ParagraphText) {
        let extents = |text: &ParagraphText| {
            let rows = 0..text.rows.len();
            rows.filter_map(|row| text.row_extent(row))
                .collect::<Vec<_>>()
        };
        let extents_before = extents(before);
        let right = extents_before.iter().map(|row| row.end);
        let right = right.fold(f32::NEG_INFINITY, f32::max);
        let left = extents_before.iter().map(|row| row.start);
        let left = left.fold(f32::INFINITY, f32::min);
        let rows = extents(new);
        let Some((_, filled)) = rows.split_last() else {
            return;
        };
        for row in filled {
            let distance = if new.is_right_to_left {
                row.start - left
            } else {
                row.end - right
            };
            // Spacing after the last glyph can differ.
            self.justified.count(distance.abs() <= 1.0);
        }
    }

    /// Adds what was measured in another file.
    fn add(&mut self, other: Self) {
        self.opened.add(&other.opened);
        self.pages.add(&other.pages);
        self.edited.add(&other.edited);
        self.same_font.add(&other.same_font);
        self.justified.add(&other.justified);
        self.others_kept.add(&other.others_kept);
        self.tags_kept.add(&other.tags_kept);
        self.found_again.add(&other.found_again);
        self.same_rows.add(&other.same_rows);
        self.same_places.add(&other.same_places);
        for (reason, count) in other.refusals {
            let total = self.refusals.entry(reason).or_default();
            *total = total.saturating_add(count);
        }
    }
}

impl fmt::Display for Quality {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(formatter, "  opened:                    {}", self.opened)?;
        writeln!(formatter, "  pages read:                {}", self.pages)?;
        writeln!(formatter, "  paragraphs edited:         {}", self.edited)?;
        writeln!(
            formatter,
            "  other text stays in place: {}",
            self.others_kept
        )?;
        writeln!(formatter, "  tags keep their text:      {}", self.tags_kept)?;
        writeln!(
            formatter,
            "  found as one again:        {}",
            self.found_again
        )?;
        writeln!(formatter, "  new word in same font:     {}", self.same_font)?;
        writeln!(formatter, "  rows still justified:      {}", self.justified)?;
        writeln!(formatter, "  same rows when undone:     {}", self.same_rows)?;
        writeln!(
            formatter,
            "  in the same places:        {}",
            self.same_places
        )?;
        for (reason, count) in &self.refusals {
            writeln!(formatter, "  failed {count} times: {reason}")?;
        }
        Ok(())
    }
}

/// A paragraph and which one it is.
struct FoundParagraph {
    /// Which one it is.
    id: ParagraphId,
    /// The paragraph.
    paragraph: TextParagraph,
}

/// The text of a paragraph and which one it is.
struct ParagraphPlace {
    /// Which one it is.
    id: ParagraphId,
    /// Its text.
    text: ParagraphText,
}

impl ParagraphPlace {
    /// The family of the font that shows the character at `index` of the paragraph in `content`.
    fn font_family(&self, content: &PageContent, index: usize) -> Option<String> {
        let glyph = self.text.characters.get(index)?.glyph?;
        let font = content
            .object(glyph.position.object)?
            .text()?
            .font
            .as_ref()?;
        Some(font.handle.traits().family.clone())
    }
}

/// A paragraph with the word that is doubled in it.
struct Sample {
    /// The paragraph.
    found: FoundParagraph,
    /// Its text.
    text: ParagraphText,
    /// The word.
    word: String,
    /// The index after its last character.
    end: usize,
}

impl Sample {
    /// Chooses the first long word on the middle row of `found`; `None` when the paragraph has a
    /// single row or no such word.
    fn new(content: &PageContent, found: FoundParagraph) -> Option<Self> {
        let text = content.paragraph_text(&found.paragraph)?;
        if text.rows.len() < 2 {
            return None;
        }
        let row = text.rows.len().saturating_sub(1).div_euclid(2);
        let characters = text.row_text(row)?;
        let words = text.characters.get(characters.clone())?;
        let mut start = characters.start;
        for word in words.split(|found| !found.character.is_alphabetic()) {
            let end = start.saturating_add(word.len());
            // A word at the end of the row could be only a part of one.
            if word.len() >= SHORTEST_WORD && end < characters.end {
                return Some(Self {
                    word: text.text_in(start..end)?,
                    end,
                    found,
                    text,
                });
            }
            start = end.saturating_add(1);
        }
        None
    }

    /// The change that adds the word again after itself.
    fn doubled(&self) -> ParagraphReplacement {
        ParagraphReplacement {
            characters: self.end..self.end,
            text: format!(" {}", self.word),
        }
    }

    /// Makes `change` to the paragraph `id` of the page at `page`.
    fn edit(
        &self,
        editor: &mut Editor,
        page: usize,
        id: ParagraphId,
        change: ParagraphReplacement,
    ) -> Result<(), safe_pdf::Error> {
        editor.edit_page(page, |page| {
            let columns = page.content().text_columns();
            let column = columns.get(id.column);
            let column = column.ok_or(safe_pdf::writer::WriteError::UnknownText)?;
            page.replace_in_paragraph(column, id.index, &[change], None)
        })
    }

    /// The paragraph after the word was added, among those of `content`.
    fn find_in(&self, content: &PageContent) -> Option<ParagraphPlace> {
        let before = self.text.text_in(0..self.end)?;
        let after = self.text.text_in(self.end..self.text.characters.len())?;
        self.nearest_in(content, &format!("{before}{}{after}", self.word))
    }

    /// The paragraph after the word was removed again, among those of `content`.
    fn find_original_in(&self, content: &PageContent) -> Option<ParagraphPlace> {
        self.nearest_in(content, &self.text.text())
    }

    /// The paragraph with the same letters as `text`, among those of `content`. Of several, it is the
    /// one nearest to where this one was.
    fn nearest_in(&self, content: &PageContent, text: &str) -> Option<ParagraphPlace> {
        let distance = |found: &ParagraphPlace| {
            let before = self.text.rows.first().map_or(0.0, |row| row.baseline);
            let after = found.text.rows.first().map_or(0.0, |row| row.baseline);
            (after - before).abs()
        };
        let found = content.paragraphs_with(text).into_iter();
        found.min_by(|a, b| distance(a).total_cmp(&distance(b)))
    }

    /// Where the added word, with the space before it, is in the new text `new`.
    fn added_word(&self, new: &ParagraphText) -> Option<Range<usize>> {
        let count = self.text.text_in(0..self.end)?.letters().chars().count();
        let letters = new.characters.iter().enumerate();
        let mut letters = letters.filter(|(_, found)| found.character.is_letter());
        let (last, _) = letters.nth(count.checked_sub(1)?)?;
        let (end, _) = letters.nth(self.word.chars().count().checked_sub(1)?)?;
        Some(last.saturating_add(1)..end.saturating_add(1))
    }

    /// The text of `content` in objects that show nothing of the paragraph.
    fn other_text(&self, content: &PageContent) -> PlacedText {
        let own: Vec<PageObjectId> = self.text.objects().collect();
        let mut others = content.clone();
        others.objects.retain(|object| !own.contains(&object.id));
        others.placed_text()
    }
}

/// The glyphs of a page with their places in hundredths of a point, and how many there are of each.
#[derive(Default)]
struct PlacedText {
    /// The counts.
    glyphs: BTreeMap<String, usize>,
}

impl PlacedText {
    /// Whether `other` has all of it.
    fn is_within(&self, other: &Self) -> bool {
        self.glyphs
            .iter()
            .all(|(glyph, count)| other.glyphs.get(glyph).is_some_and(|other| other >= count))
    }
}

/// The letters within each marked-content sequence of a page, in the order of their characters.
#[derive(Default)]
struct TaggedText {
    /// Those of each sequence.
    sequences: Vec<Vec<char>>,
}

impl TaggedText {
    /// Whether nothing is tagged.
    fn is_empty(&self) -> bool {
        self.sequences.is_empty()
    }

    /// Whether `new` has the same sequences, of which one has `word` too.
    fn gains_only(&self, new: &Self, word: &str) -> bool {
        if self.sequences.len() != new.sequences.len() {
            return false;
        }
        let pairs = self.sequences.iter().zip(&new.sequences);
        let mut changed = pairs.filter(|(before, after)| before != after);
        let Some((before, after)) = changed.next() else {
            // The word is not in a sequence.
            return true;
        };
        let mut expected = before.clone();
        expected.extend(word.letters().chars());
        expected.sort_unstable();
        expected == *after && changed.next().is_none()
    }
}

/// Letters as opposed to what breaking lines can change.
trait Letter {
    /// Whether it is neither a space nor a hyphen.
    fn is_letter(&self) -> bool;
}

impl Letter for char {
    fn is_letter(&self) -> bool {
        !self.is_whitespace() && !matches!(self, '-' | '\u{AD}' | '\u{2010}')
    }
}

/// Text without what breaking lines can change.
trait Letters {
    /// The characters that are neither spaces nor hyphens.
    fn letters(&self) -> String;
}

impl Letters for str {
    fn letters(&self) -> String {
        self.chars().filter(char::is_letter).collect()
    }
}

/// What is compared about pages.
trait ComparedPage {
    /// The paragraphs with the same letters as `text`.
    fn paragraphs_with(&self, text: &str) -> Vec<ParagraphPlace>;

    /// The visible glyphs.
    fn placed_text(&self) -> PlacedText;

    /// The letters by the marked content they are in.
    fn tagged_text(&self) -> TaggedText;
}

impl ComparedPage for PageContent {
    fn paragraphs_with(&self, text: &str) -> Vec<ParagraphPlace> {
        let letters = text.letters();
        let mut same = Vec::new();
        for (column, found) in self.text_columns().iter().enumerate() {
            for (index, paragraph) in found.paragraphs.iter().enumerate() {
                let text = self.paragraph_text(paragraph);
                if let Some(text) = text.filter(|text| text.text().letters() == letters) {
                    let id = ParagraphId { column, index };
                    same.push(ParagraphPlace { id, text });
                }
            }
        }
        same
    }

    fn placed_text(&self) -> PlacedText {
        let mut placed = PlacedText::default();
        for object in &self.objects {
            let (Some(text), Some(to_page)) = (object.text(), object.text_to_page()) else {
                continue;
            };
            let size = object.font_size().unwrap_or_default();
            for glyph in text.glyphs.iter().filter(|glyph| glyph.is_visible()) {
                let start = to_page.map_point(glyph.offset);
                let unicode = &glyph.unicode;
                let glyph = format!("{unicode:?} {:.2} {:.2} {size:.2}", start.x, start.y);
                let count = placed.glyphs.entry(glyph).or_default();
                *count = count.saturating_add(1);
            }
        }
        placed
    }

    fn tagged_text(&self) -> TaggedText {
        let mut tagged = TaggedText::default();
        let mut open = Vec::new();
        let mut objects = self.objects.iter().peekable();
        for (index, operator) in self.stream.operators.iter().enumerate() {
            match operator {
                Operator::BeginMarkedContent { .. } | Operator::BeginMarkedContentWithProps(_) => {
                    open.push(tagged.sequences.len());
                    tagged.sequences.push(Vec::new());
                }
                Operator::EndMarkedContent => {
                    open.pop();
                }
                _ => {}
            }
            while let Some(object) = objects.next_if(|object| object.operators.contains(&index)) {
                let sequence = open.last().and_then(|open| tagged.sequences.get_mut(*open));
                if let Some((sequence, text)) = sequence.zip(object.text()) {
                    sequence.extend(text.text().letters().chars());
                }
            }
        }
        for sequence in &mut tagged.sequences {
            sequence.sort_unstable();
        }
        tagged
    }
}

/// What is compared about paragraphs.
trait ComparedParagraph {
    /// Whether `other` has the same text on each row.
    fn has_rows_of(&self, other: &Self) -> bool;

    /// Whether the rows of `other` are in the same places.
    fn is_where(&self, other: &Self) -> bool;
}

impl ComparedParagraph for ParagraphText {
    fn has_rows_of(&self, other: &Self) -> bool {
        let rows = |text: &Self| {
            let rows = text.rows.iter();
            let rows = rows.map(|row| text.text_in(row.characters.clone()));
            rows.map(|row| row.unwrap_or_default().letters())
                .collect::<Vec<_>>()
        };
        rows(self) == rows(other)
    }

    fn is_where(&self, other: &Self) -> bool {
        let mut rows = self.rows.iter().zip(&other.rows).enumerate();
        rows.all(|(index, (row, other_row))| {
            let extents = self.row_extent(index).zip(other.row_extent(index));
            extents.is_some_and(|(extent, other)| {
                (row.baseline - other_row.baseline).abs() <= TOLERANCE
                    && (extent.start - other.start).abs() <= TOLERANCE
                    && (extent.end - other.end).abs() <= TOLERANCE
            })
        })
    }
}
