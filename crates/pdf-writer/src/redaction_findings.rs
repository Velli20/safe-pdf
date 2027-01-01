//! What redacting the content of a document found.

use std::collections::BTreeSet;

use bytes::Bytes;
use pdf_graphics::ConvexArea;
use pdf_page_content::{PageContent, TextLine, TextQuery};

use crate::{
    redaction_removals::{NodeRemovals, RemovalCause},
    redaction_report::{RedactionProblem, RedactionReport},
    redaction_sequences::MarkedPlace,
    redaction_uses::ContentUses,
};

/// The fewest characters of text from an area that is searched for elsewhere. Shorter ones are too
/// common to tell anything.
const FEWEST_REPEATED: usize = 4;

/// What is collected while content is redacted.
#[derive(Debug, Default)]
pub(crate) struct RedactionFindings {
    /// What was removed.
    pub(crate) report: RedactionReport,
    /// What could not be.
    pub(crate) problems: Vec<RedactionProblem>,
    /// The marked content that something was removed from.
    pub(crate) touched: BTreeSet<MarkedPlace>,
    /// The data of streams that were redacted for one use, which must not stay in the file.
    pub(crate) originals: Vec<Bytes>,
    /// The uses of content that can be drawn in several places.
    pub(crate) uses: ContentUses,
    /// The extents of the rows of the current page in which text moved.
    pub(crate) changed_rows: Vec<ConvexArea>,
    /// The texts that were in areas.
    pub(crate) covered_texts: BTreeSet<String>,
}

impl RedactionFindings {
    /// Records a problem, once.
    pub(crate) fn add_problem(&mut self, problem: RedactionProblem) {
        if !self.problems.contains(&problem) {
            self.problems.push(problem);
        }
    }

    /// Records why the new file cannot be checked.
    pub(crate) fn add_unchecked(&mut self, reason: String) {
        self.add_problem(RedactionProblem::Unchecked(reason));
    }

    /// Records the texts of `content` that `removals` take because of areas.
    pub(crate) fn add_covered_texts(&mut self, content: &PageContent, removals: &NodeRemovals<'_>) {
        for line in &content.lines {
            let texts = covered_texts(line, removals);
            self.covered_texts.extend(texts);
        }
    }

    /// Queries for the texts that were in areas.
    pub(crate) fn covered_queries(&self) -> Vec<TextQuery> {
        let query = |text: &String| TextQuery {
            text: text.clone(),
            matches_case: false,
            whole_words: true,
        };
        self.covered_texts.iter().map(query).collect()
    }
}

/// The connected parts of `line` that are removed because of areas.
fn covered_texts(line: &TextLine, removals: &NodeRemovals<'_>) -> Vec<String> {
    let mut texts = vec![String::new()];
    for found in &line.characters {
        let is_covered = found
            .glyph
            .is_none_or(|glyph| removals.glyphs.get(&glyph) == Some(&RemovalCause::Area));
        match texts.last_mut() {
            Some(text) if is_covered => text.push(found.character),
            _ => texts.push(String::new()),
        }
    }
    texts
        .iter()
        .map(|text| text.trim())
        .filter(|text| text.chars().count() >= FEWEST_REPEATED)
        .map(str::to_owned)
        .collect()
}
