//! Commands for scanned pages.

use std::{io::Write, path::PathBuf};

use pdf_page_content::PageScan;
use safe_pdf::{Document, Editor, Error, SaveMode};

use crate::{
    cli_error::{CliError, read_file, write_file},
    invocation::Arguments,
    word_table::WordTable,
};

/// The smallest angle worth straightening, in degrees.
const LEAST_SKEW: f32 = 0.05;

/// Lists scanned pages, or changes them.
pub(crate) enum ScanCommand {
    /// Lists which pages are scans.
    List,
    /// Adds recognized words as invisible text.
    AddText {
        /// The file to write.
        output: ScanOutput,
        /// The file with the words.
        words: PathBuf,
    },
    /// Turns pages back whose paper was not straight.
    Straighten {
        /// The file to write.
        output: ScanOutput,
        /// The clockwise angle the lines are turned by; measured when `None`.
        skew: Option<f32>,
    },
}

/// Where a changed document goes.
pub(crate) struct ScanOutput {
    /// The file.
    path: PathBuf,
    /// Whether the changes are appended to the original file.
    is_incremental: bool,
}

impl ScanCommand {
    /// Takes the arguments of the command `name`; `None` when it is not one of these.
    pub(crate) fn parse(name: &str, arguments: &mut Arguments) -> Result<Option<Self>, CliError> {
        Ok(Some(match name {
            "scans" => Self::List,
            "add-recognized-text" => Self::AddText {
                output: ScanOutput::parse(arguments)?,
                words: arguments.positional("table of words")?.into(),
            },
            "straighten-page" => Self::Straighten {
                output: ScanOutput::parse(arguments)?,
                skew: arguments.option("--degrees")?,
            },
            _ => return Ok(None),
        }))
    }

    /// Runs the command for the page at the index `page`, or else for all it applies to.
    pub(crate) fn run(
        &self,
        document: Document,
        page: Option<usize>,
        out: &mut impl Write,
    ) -> Result<(), CliError> {
        match self {
            Self::List => list(&document, page, out),
            Self::AddText { output, words } => {
                let table = read_file(words)?;
                let table: WordTable = String::from_utf8_lossy(&table).parse()?;
                let editor = add_text(document, table, page, out)?;
                output.write(editor, out)
            }
            Self::Straighten { output, skew } => {
                let page = page.unwrap_or_default();
                let skew = match skew {
                    Some(skew) => *skew,
                    None => {
                        let image = document.page(page)?.rasterize_for_recognition()?;
                        image.skew()?.ok_or(CliError::UnknownSkew)?.degrees
                    }
                };
                if skew.abs() < LEAST_SKEW {
                    return Err(CliError::NotSkewed);
                }
                let mut editor = document.edit();
                editor.straighten_page(page, skew)?;
                writeln!(out, "turned the page back by {skew:.2} degrees")?;
                output.write(editor, out)
            }
        }
    }
}

impl ScanOutput {
    /// Takes the output file and how it is written.
    fn parse(arguments: &mut Arguments) -> Result<Self, CliError> {
        Ok(Self {
            path: arguments.positional("output file")?.into(),
            is_incremental: arguments.switch("--incremental"),
        })
    }

    /// Writes the document of `editor`.
    fn write(&self, editor: Editor, out: &mut impl Write) -> Result<(), CliError> {
        let mode = if self.is_incremental {
            SaveMode::Incremental
        } else {
            editor.default_save_mode()
        };
        let mut file = Vec::new();
        editor.save(mode, &mut file)?;
        write_file(&self.path, &file)?;
        writeln!(out, "wrote {}", self.path.display())?;
        Ok(())
    }
}

/// Lists what the pages consist of.
fn list(document: &Document, page: Option<usize>, out: &mut impl Write) -> Result<(), CliError> {
    let pages = match page {
        Some(page) => page..page.saturating_add(1),
        None => 0..document.page_count(),
    };
    for index in pages {
        let number = index.saturating_add(1);
        let scan = document.page(index).and_then(|page| page.scan());
        match scan {
            Ok(scan) => writeln!(out, "page {number}: {}", described(&scan))?,
            Err(error @ Error::MissingPageBox { .. }) => writeln!(out, "page {number}: {error}")?,
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

/// Says what a page with this `scan` consists of.
fn described(scan: &PageScan) -> String {
    if !scan.is_scan() {
        return "no scan".to_owned();
    }
    let text = match scan {
        PageScan {
            has_hidden_text: true,
            ..
        } => "with recognized text",
        PageScan {
            has_visible_text: true,
            ..
        } => "with visible text only",
        _ => "without text",
    };
    match scan.resolution {
        Some(resolution) => format!("scan {text}, {resolution:.0} DPI"),
        None => format!("scan {text}"),
    }
}

/// Adds the words of `table` to the page at the index `page`, or else to the pages with the
/// numbers that the table has.
fn add_text(
    document: Document,
    table: WordTable,
    page: Option<usize>,
    out: &mut impl Write,
) -> Result<Editor, CliError> {
    let count = document.page_count();
    if page.is_some() && table.pages.len() > 1 {
        let message = "--page needs a table with the words of one page";
        return Err(CliError::Usage(message.into()));
    }
    let mut editor = document.edit();
    let mut added = 0_usize;
    for (number, text) in table.pages {
        let index = page.unwrap_or_else(|| number.saturating_sub(1));
        if index >= count {
            return Err(CliError::NoSuchPage { index, count });
        }
        let words = editor.add_recognized_text(index, &text)?;
        added = added.saturating_add(words);
    }
    if added == 0 {
        return Err(CliError::NoWords);
    }
    writeln!(out, "added {added} words")?;
    Ok(editor)
}
