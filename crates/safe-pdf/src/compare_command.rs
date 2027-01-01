//! The command that compares two documents.

use std::{
    io::Write,
    path::{Path, PathBuf},
};

use safe_pdf::{
    Document, PageDifference,
    compare::{
        AppearanceTolerance, DifferenceKind, DocumentDifferences, PageLook, PageMatching, PagePair,
        TextRange,
    },
    graphics::geometry::Bounds,
};

use crate::{
    cli_error::{CliError, open_document},
    commands::{Extent, Outcome},
};

/// The most characters of a text that are printed.
const LONGEST_TEXT: usize = 200;

/// Compares a document with another one.
pub(crate) struct CompareCommand {
    /// The document after.
    pub(crate) other: PathBuf,
    /// The password of that document.
    pub(crate) other_password: Option<String>,
    /// The pixels per point to draw pages at, when their appearance is compared too.
    pub(crate) appearance_scale: Option<f32>,
}

impl CompareCommand {
    /// Lists what differs between the document `before` and the other one.
    pub(crate) fn run(&self, before: &Document, out: &mut impl Write) -> Result<Outcome, CliError> {
        let after = open_document(Path::new(&self.other), self.other_password.as_deref())?;
        let mut differences = before.compare(&after).into_differences()?;
        let mut is_same = differences.is_same_text();
        write_text(&differences, out)?;
        if let Some(scale) = self.appearance_scale {
            let pages = AppearancePages {
                before,
                after: &after,
                scale,
            };
            pages.match_textless(&mut differences.pages)?;
            is_same &= !differences.pages.has_unmatched_textless();
            is_same &= pages.compare(&differences.pages.pairs, out)?;
        }
        write_unmatched(&differences.pages, out)?;
        if is_same {
            writeln!(out, "no differences")?;
            return Ok(Outcome::Done);
        }
        Ok(Outcome::Different)
    }
}

/// The pages whose appearance is compared.
struct AppearancePages<'a> {
    /// The document before.
    before: &'a Document,
    /// The document after.
    after: &'a Document,
    /// The pixels per point.
    scale: f32,
}

impl AppearancePages<'_> {
    /// Matches the pages without text in `matching` by how they look.
    fn match_textless(&self, matching: &mut PageMatching) -> Result<(), CliError> {
        let looks = |document: &Document, pages: &[usize]| {
            let pages = pages.iter();
            pages
                .map(|page| document.page(*page)?.look())
                .collect::<Result<Vec<PageLook>, safe_pdf::Error>>()
        };
        if matching.textless_before.is_empty() || matching.textless_after.is_empty() {
            return Ok(());
        }
        let before = looks(self.before, &matching.textless_before)?;
        let after = looks(self.after, &matching.textless_after)?;
        matching.match_textless(&before, &after);
        Ok(())
    }

    /// Lists where the pages of `pairs` look different. Returns whether all look the same.
    fn compare(&self, pairs: &[PagePair], out: &mut impl Write) -> Result<bool, CliError> {
        let mut is_same = true;
        for pair in pairs {
            let before = self.before.page(pair.before)?;
            let after = self.after.page(pair.after)?;
            let tolerance = AppearanceTolerance::default();
            let difference = before.compare_appearance(&after, self.scale, tolerance)?;
            is_same &= difference.is_empty();
            write_appearance(*pair, &difference, out)?;
        }
        Ok(is_same)
    }
}

/// Lists the differences between texts.
fn write_text(differences: &DocumentDifferences, out: &mut impl Write) -> Result<(), CliError> {
    for difference in &differences.text {
        let (before, after) = (&difference.before, &difference.after);
        match difference.kind() {
            DifferenceKind::Added => {
                write!(out, "added    {}: {}", place(after), shortened(after))?;
            }
            DifferenceKind::Removed => {
                write!(out, "removed  {}: {}", place(before), shortened(before))?;
            }
            DifferenceKind::Changed => {
                write!(out, "changed  {} -> {}: ", place(before), place(after))?;
                write!(out, "{} -> {}", shortened(before), shortened(after))?;
            }
        }
        let note = if difference.is_repeated {
            " (repeated on several pages)"
        } else {
            ""
        };
        writeln!(out, "{note}")?;
    }
    for moved in &differences.moved {
        let (before, after) = (place(&moved.before), place(&moved.after));
        writeln!(
            out,
            "moved    {before} -> {after}: {}",
            shortened(&moved.after)
        )?;
    }
    Ok(())
}

/// Lists the pages that are only in one document.
fn write_unmatched(matching: &PageMatching, out: &mut impl Write) -> Result<(), CliError> {
    write_pages(&matching.removed, "only before", out)?;
    write_pages(&matching.added, "only after", out)
}

/// Prints `meaning` with `pages`, whose indices are in order, as numbers and ranges.
fn write_pages(pages: &[usize], meaning: &str, out: &mut impl Write) -> Result<(), CliError> {
    if pages.is_empty() {
        return Ok(());
    }
    let ranges = pages.chunk_by(|page, next| page.saturating_add(1) == *next);
    let ranges = ranges.filter_map(|range| {
        let first = range.first()?.saturating_add(1);
        let last = range.last()?.saturating_add(1);
        Some(if first == last {
            first.to_string()
        } else {
            format!("{first}-{last}")
        })
    });
    let ranges: Vec<_> = ranges.collect();
    writeln!(out, "pages    {meaning}: {}", ranges.join(", "))?;
    Ok(())
}

/// Lists where the pages of `pair` look different.
fn write_appearance(
    pair: PagePair,
    difference: &PageDifference,
    out: &mut impl Write,
) -> Result<(), CliError> {
    let before = pair.before.saturating_add(1);
    let after = pair.after.saturating_add(1);
    if difference.is_size_changed {
        writeln!(out, "size     page {before} -> page {after}")?;
    }
    for area in &difference.areas {
        let (from, to) = (Extent(area.before), Extent(area.after));
        writeln!(
            out,
            "looks    page {before} at {from} -> page {after} at {to}"
        )?;
    }
    Ok(())
}

/// Tells where `range` starts: the page and the area on the first line.
fn place(range: &TextRange) -> String {
    let Some(area) = range.areas.first() else {
        return "unknown place".to_owned();
    };
    let page = area.page.saturating_add(1);
    match area.quad.bounds() {
        Some(bounds) => format!("page {page} at {}", Extent(bounds)),
        None => format!("page {page}"),
    }
}

/// The text of `range` in quotes, without its middle when it is long.
fn shortened(range: &TextRange) -> String {
    let text = range.text.replace(char::is_control, " ");
    let length = text.chars().count();
    if length <= LONGEST_TEXT {
        return format!("\"{text}\"");
    }
    let part = LONGEST_TEXT / 2;
    let start: String = text.chars().take(part).collect();
    let end: String = text.chars().skip(length.saturating_sub(part)).collect();
    format!("\"{start} ... {end}\"")
}
