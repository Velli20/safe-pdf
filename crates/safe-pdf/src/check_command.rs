//! The command that checks a document for accessibility.

use std::{io::Write, str::FromStr};

use safe_pdf::{
    Editor,
    writer::{AccessibilityFinding, AccessibilityFindingKind, Conformance},
};

use crate::{
    cli_error::CliError,
    commands::{Extent, Outcome},
};

/// Checks a document by the rules of a standard.
pub(crate) struct CheckCommand {
    /// The standard.
    pub(crate) standard: AccessibilityStandard,
}

/// A standard as it is given in the command line.
pub(crate) struct AccessibilityStandard(Conformance);

/// The text names no standard.
#[derive(Debug)]
pub(crate) struct UnknownStandard;

impl Default for AccessibilityStandard {
    fn default() -> Self {
        Self(Conformance::PdfUa1)
    }
}

impl FromStr for AccessibilityStandard {
    type Err = UnknownStandard;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name.to_ascii_lowercase().as_str() {
            "ua-1" => Ok(Self(Conformance::PdfUa1)),
            "ua-2" => Ok(Self(Conformance::PdfUa2)),
            _ => Err(UnknownStandard),
        }
    }
}

impl CheckCommand {
    /// Lists the problems of the document of `editor`, and what a person has to look at.
    pub(crate) fn run(
        &self,
        mut editor: Editor,
        out: &mut impl Write,
    ) -> Result<Outcome, CliError> {
        let AccessibilityStandard(standard) = self.standard;
        let findings = editor.check_accessibility(standard)?;
        let (problems, reviews): (Vec<_>, Vec<_>) =
            findings.iter().partition(|finding| finding.is_violation());
        writeln!(out, "problems: {}", problems.len())?;
        for finding in &problems {
            write_finding(finding, out)?;
        }
        writeln!(out, "for a person to check: {}", reviews.len())?;
        for finding in reviews {
            write_finding(finding, out)?;
        }
        if problems.is_empty() {
            return Ok(Outcome::Done);
        }
        Ok(Outcome::Flawed)
    }
}

/// Writes what `finding` is about and where it is.
fn write_finding(finding: &AccessibilityFinding, out: &mut impl Write) -> Result<(), CliError> {
    match finding.page {
        Some(page) => write!(out, "  page {}", page.saturating_add(1))?,
        None => write!(out, "  document")?,
    }
    if let Some(bounds) = finding.bounds {
        write!(out, ", {}", Extent(bounds))?;
    }
    if let Some(object) = finding.object {
        write!(out, ", object {}", object.number)?;
    }
    match finding.kind {
        AccessibilityFindingKind::Violation(violation) => writeln!(out, ": {violation}")?,
        AccessibilityFindingKind::Review(topic) => writeln!(out, ": {topic}")?,
    }
    Ok(())
}
