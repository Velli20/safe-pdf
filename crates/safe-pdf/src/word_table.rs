//! Words that an OCR engine wrote as a table.

use std::{collections::BTreeMap, str::FromStr};

use pdf_graphics::{Size, rect::Rect};
use pdf_writer::{RecognizedLine, RecognizedText, RecognizedWord};
use thiserror::Error;

/// Why a table of words cannot be read.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub(crate) enum WordTableError {
    /// A column is missing in the header.
    #[error("the table of words has no column {0:?}")]
    MissingColumn(&'static str),
    /// A number is missing or not one.
    #[error("line {line} of the table of words has no number for {column:?}")]
    InvalidNumber { line: usize, column: &'static str },
    /// Words come before the size of the image they are on.
    #[error("line {line} of the table of words is on a page whose size is not given before")]
    UnknownPageSize { line: usize },
}

/// The tab-separated values that Tesseract writes: one row for each page, block, paragraph, line
/// and word, with its level, position and text.
pub(crate) struct WordTable {
    /// The words of each page by its number in the table.
    pub(crate) pages: BTreeMap<usize, RecognizedText>,
}

/// The level of rows for pages, which have the size of the image.
const PAGE_LEVEL: usize = 1;
/// The level of rows for lines.
const LINE_LEVEL: usize = 4;
/// The level of rows for words.
const WORD_LEVEL: usize = 5;

/// The places of the columns.
struct Columns {
    level: Column,
    page: Column,
    left: Column,
    top: Column,
    width: Column,
    height: Column,
    text: Column,
}

/// The place of a column.
struct Column {
    /// The name in the header.
    name: &'static str,
    /// The number of columns before it.
    index: usize,
}

impl Column {
    /// Finds the column `name` in `header`.
    fn find(name: &'static str, header: &str) -> Result<Self, WordTableError> {
        let mut names = header.split('\t').map(str::trim);
        let index = names.position(|other| other == name);
        let index = index.ok_or(WordTableError::MissingColumn(name))?;
        Ok(Self { name, index })
    }
}

impl Columns {
    /// Finds the columns in `header`.
    fn find(header: &str) -> Result<Self, WordTableError> {
        let column = |name| Column::find(name, header);
        Ok(Self {
            level: column("level")?,
            page: column("page_num")?,
            left: column("left")?,
            top: column("top")?,
            width: column("width")?,
            height: column("height")?,
            text: column("text")?,
        })
    }
}

/// A row after the header.
struct Row<'a> {
    /// Its number in the file, from 1.
    line: usize,
    /// The values.
    values: Vec<&'a str>,
}

impl<'a> Row<'a> {
    /// The value in `column`, empty when the row is too short.
    fn text(&self, column: &Column) -> &'a str {
        self.values.get(column.index).copied().unwrap_or_default()
    }

    /// The number in `column`.
    fn number<T: FromStr>(&self, column: &Column) -> Result<T, WordTableError> {
        let number = self.text(column).trim().parse();
        number.map_err(|_| WordTableError::InvalidNumber {
            line: self.line,
            column: column.name,
        })
    }
}

impl FromStr for WordTable {
    type Err = WordTableError;

    fn from_str(table: &str) -> Result<Self, Self::Err> {
        let mut lines = table.lines();
        let columns = Columns::find(lines.next().unwrap_or_default())?;
        let mut pages: BTreeMap<usize, RecognizedText> = BTreeMap::new();
        for (line, text) in (2..).zip(lines) {
            if text.trim().is_empty() {
                continue;
            }
            let row = Row {
                line,
                values: text.split('\t').collect(),
            };
            let page = row.number(&columns.page)?;
            let level: usize = row.number(&columns.level)?;
            if level == PAGE_LEVEL {
                let image_size =
                    Size::new(row.number(&columns.width)?, row.number(&columns.height)?);
                let lines = Vec::new();
                pages.insert(page, RecognizedText { image_size, lines });
                continue;
            }
            let Some(text) = pages.get_mut(&page) else {
                return Err(WordTableError::UnknownPageSize { line });
            };
            match level {
                LINE_LEVEL => text.lines.push(RecognizedLine::default()),
                WORD_LEVEL => {
                    let left: f32 = row.number(&columns.left)?;
                    let top: f32 = row.number(&columns.top)?;
                    let area = Rect {
                        left,
                        top,
                        right: left + row.number::<f32>(&columns.width)?,
                        bottom: top + row.number::<f32>(&columns.height)?,
                    };
                    let word = RecognizedWord::new(row.text(&columns.text), area);
                    match text.lines.last_mut() {
                        Some(line) => line.words.push(word),
                        None => text.lines.push(RecognizedLine { words: vec![word] }),
                    }
                }
                _ => {}
            }
        }
        Ok(Self { pages })
    }
}
