//! Comparing the text of documents.

use pdf_compare::{DocumentDifferences, DocumentText, TextComparison};
use pdf_page_content::PageText;

use crate::{Document, Error};

/// The share of the work that reading the pages takes.
const READING_SHARE: f32 = 0.9;

/// Compares the text of two documents, one page or part of the text at a time.
///
/// The caller can show the progress between steps, or stop by dropping it:
///
/// ```no_run
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let before = safe_pdf::Document::open(std::fs::read("before.pdf")?)?;
/// let after = safe_pdf::Document::open(std::fs::read("after.pdf")?)?;
/// let mut comparison = before.compare(&after);
/// while !comparison.is_finished() {
///     comparison.step()?;
///     println!("{:.0} %", 100.0 * comparison.progress());
/// }
/// for difference in comparison.into_differences()?.text {
///     println!("{:?} -> {:?}", difference.before.text, difference.after.text);
/// }
/// # Ok(())
/// # }
/// ```
///
/// The documentation of [`compare`](crate::compare) tells what is a difference. Text in annotations and form fields
/// is not compared, while text in hidden layers is.
pub struct DocumentComparison<'a> {
    /// The document before.
    before: ReadDocument<'a>,
    /// The document after.
    after: ReadDocument<'a>,
    /// The comparison of the texts, once they are read.
    text: Option<TextComparison>,
}

/// A document whose text is read.
struct ReadDocument<'a> {
    /// The document.
    document: &'a Document,
    /// The text of the pages read so far.
    text: DocumentText,
}

impl<'a> ReadDocument<'a> {
    /// Starts with no page read.
    fn new(document: &'a Document) -> Self {
        Self {
            document,
            text: DocumentText::default(),
        }
    }

    /// Whether all pages are read.
    fn is_read(&self) -> bool {
        self.text.page_count() >= self.document.page_count()
    }

    /// Reads the next page. One that cannot be read is added as a page without text.
    fn read_page(&mut self) -> Result<(), Error> {
        let index = self.text.page_count();
        let text = self.document.renderer().page_text(index);
        let result = text.map(|text| self.text.add_page(&text));
        if result.is_err() {
            self.text.add_page(&PageText::default());
        }
        Ok(result?)
    }
}

impl<'a> DocumentComparison<'a> {
    /// Prepares to compare two documents.
    pub(crate) fn new(before: &'a Document, after: &'a Document) -> Self {
        Self {
            before: ReadDocument::new(before),
            after: ReadDocument::new(after),
            text: None,
        }
    }

    /// Whether nothing is left to do.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.text.as_ref().is_some_and(TextComparison::is_finished)
    }

    /// How much of the work is done, from 0 to 1. It never decreases.
    #[must_use]
    pub fn progress(&self) -> f32 {
        if let Some(text) = &self.text {
            return READING_SHARE + (1.0 - READING_SHARE) * text.progress();
        }
        let sides = [&self.before, &self.after];
        let read: usize = sides.iter().map(|side| side.text.page_count()).sum();
        let pages: usize = sides.iter().map(|side| side.document.page_count()).sum();
        let share = |count: usize| num_traits::cast::<_, f32>(count).unwrap_or(f32::MAX);
        READING_SHARE * share(read) / share(pages.max(1))
    }

    /// Reads one page, or does the next part of comparing the text. It does nothing when the
    /// comparison is finished.
    ///
    /// # Errors
    /// Fails when a page cannot be read. The caller can continue, and the page then counts as one
    /// without text.
    pub fn step(&mut self) -> Result<(), Error> {
        if let Some(text) = &mut self.text {
            text.step();
            return Ok(());
        }
        for side in [&mut self.before, &mut self.after] {
            if !side.is_read() {
                return side.read_page();
            }
        }
        let before = std::mem::take(&mut self.before.text);
        let after = std::mem::take(&mut self.after.text);
        self.text = Some(TextComparison::new(before, after));
        Ok(())
    }

    /// Does what is left of the work, and returns the differences.
    ///
    /// # Errors
    /// Fails when a page cannot be read.
    pub fn into_differences(mut self) -> Result<DocumentDifferences, Error> {
        loop {
            match self.text {
                Some(text) => return Ok(text.into_differences()),
                None => self.step()?,
            }
        }
    }
}
