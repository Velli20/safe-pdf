//! The check of a redacted file.
//!
//! It reads the written bytes like any other file and knows nothing of how they came about but what
//! had to be removed.

use std::collections::{BTreeMap, BTreeSet};

use bytes::Bytes;
use pdf_document::{document::PdfDocument, reader::PdfReader};
use pdf_graphics::quad::Quad;
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
};
use pdf_text_engine::FontSystem;

use crate::{
    redaction::{Redaction, Retention},
    redaction_area_check::PageCheck,
    redaction_bytes::EncodedTexts,
    redaction_findings::RedactionFindings,
    redaction_report::RedactionProblem,
    redaction_search::ObjectSearch,
};

/// Checks a new file.
pub(crate) struct RedactionCheck<'a> {
    /// What had to be removed.
    pub(crate) redaction: &'a Redaction,
    /// What was found while it was, to which the check adds.
    pub(crate) findings: &'a mut RedactionFindings,
    /// Loads fonts.
    pub(crate) fonts: &'a FontSystem,
}

impl RedactionCheck<'_> {
    /// Reads `file`, which `password` opens, and adds to the findings whatever should not be in it.
    pub(crate) fn run(&mut self, file: Bytes, password: Option<&[u8]>) {
        let report = match PdfReader.read_with_report(file, password) {
            Ok(report) => report,
            Err(error) => {
                self.findings.add_unchecked(error.to_string());
                return;
            }
        };
        if let Some(diagnostic) = report.diagnostics().first() {
            self.findings.add_unchecked(format!("{diagnostic:?}"));
        }
        let document = report.document();
        let trailer = &document.origin().trailer().dictionary;
        if trailer.get(b"Prev").is_some() {
            let reason = "it has an earlier revision".to_owned();
            self.findings.add_unchecked(reason);
        }

        let covered = match self.redaction.repeated_text {
            Some(Retention::Keep) => Vec::new(),
            Some(Retention::Remove) | None => self.findings.covered_queries(),
        };
        let attached = self.attached_files(document);
        ObjectSearch {
            redaction: self.redaction,
            document,
            fonts: self.fonts,
            encoded: EncodedTexts::new(&self.redaction.texts),
            covered,
            attached,
            findings: self.findings,
        }
        .run();
        self.check_areas(document);
    }

    /// Looks for content in the areas of `document`.
    fn check_areas(&mut self, document: &PdfDocument) {
        let mut areas: BTreeMap<usize, Vec<&Quad>> = BTreeMap::new();
        for area in &self.redaction.areas {
            areas.entry(area.page).or_default().push(&area.quad);
        }
        for (page, areas) in areas {
            let check = PageCheck::read(document, page, &areas, self.fonts);
            if check.is_none_or(|check| !check.is_clear()) {
                let problem = RedactionProblem::RemainingContent(page);
                self.findings.add_problem(problem);
            }
        }
    }

    /// Counts the attached files of `document` and returns their objects.
    fn attached_files(&mut self, document: &PdfDocument) -> BTreeSet<ObjectId> {
        let mut attached = BTreeSet::new();
        let mut pending: Vec<&ObjectVariant> = document.objects().source().map.values().collect();
        while let Some(value) = pending.pop() {
            let entries = match value {
                ObjectVariant::Dictionary(entries) => entries,
                ObjectVariant::Stream(stream) => &stream.dictionary,
                ObjectVariant::Array(array) => {
                    pending.extend(array.iter());
                    continue;
                }
                _ => continue,
            };
            pending.extend(entries.iter().map(|(_, value)| value));
            let files: Option<Dictionary> = document.objects().lenient(entries, b"EF");
            attached.extend(
                files
                    .iter()
                    .flat_map(Dictionary::iter)
                    .filter_map(|(_, file)| match file {
                        ObjectVariant::Reference(file) => Some(*file),
                        _ => None,
                    }),
            );
        }
        if self.redaction.attachments == Some(Retention::Keep) {
            self.findings.report.kept_attachments = attached.len();
        } else if !attached.is_empty() {
            let problem = RedactionProblem::Attachments(attached.len());
            self.findings.add_problem(problem);
        }
        attached
    }
}
