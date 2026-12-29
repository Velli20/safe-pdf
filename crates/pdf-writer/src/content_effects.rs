//! The effects of existing content on what is drawn after it.

use std::collections::BTreeSet;

use pdf_content_stream_operators::variants::PdfOperatorVariant;

use crate::{
    content_builder::ContentBuilder, content_sections::ContentSections, error::WriteResult,
};

/// What existing content leaves behind, and what it takes to undo that.
#[derive(Debug, Default)]
pub(crate) struct ContentEffects {
    /// The saves needed before the content, so that one is left whatever it restores.
    saves: usize,
    /// The restores needed after the content to return to the state before it.
    restores: usize,
    /// The ends of marked content missing from the content.
    marked_content_ends: usize,
    /// The marked-content identifiers in use.
    pub(crate) marked_content: BTreeSet<u32>,
}

impl ContentEffects {
    /// The effects of content with these `sections`.
    pub(crate) fn of(sections: &ContentSections) -> Self {
        let unmatched_restores = sections.unmatched_restores.len();
        let groups = sections.groups.iter();
        let open_groups = groups.filter(|group| group.end.is_none()).count();
        let marked = sections.marked.iter();
        let open_marked = marked.filter(|marked| marked.section.end.is_none()).count();
        // Content that is enclosed already does not get another pair, so that adding to a page
        // many times does not nest it ever deeper.
        let enclosing = usize::from(sections.is_exposed || unmatched_restores > 0);
        Self {
            saves: unmatched_restores.saturating_add(enclosing),
            restores: open_groups.saturating_add(enclosing),
            marked_content_ends: open_marked,
            marked_content: sections
                .marked
                .iter()
                .filter_map(|marked| marked.identifier)
                .collect(),
        }
    }

    /// The effects once the content also returns to the state before it.
    pub(crate) fn undone(self) -> Self {
        Self {
            saves: 0,
            restores: 0,
            marked_content_ends: 0,
            ..self
        }
    }

    /// The operators to put before the content.
    pub(crate) fn opening(&self) -> ContentBuilder {
        let mut content = ContentBuilder::default();
        content.push_repeated(&PdfOperatorVariant::SaveGraphicsState, self.saves);
        content
    }

    /// The operators after the content that return to the graphics state a page starts with.
    pub(crate) fn closing(&self) -> ContentBuilder {
        let mut content = ContentBuilder::default();
        content.push_repeated(&PdfOperatorVariant::RestoreGraphicsState, self.restores);
        content.push_repeated(
            &PdfOperatorVariant::EndMarkedContent,
            self.marked_content_ends,
        );
        content
    }

    /// Draws `added` after `content`, which has these effects, in the graphics state a page
    /// starts with.
    ///
    /// # Errors
    /// Fails when an operand of `added` cannot be written.
    pub(crate) fn follow(&self, content: Vec<u8>, added: &ContentBuilder) -> WriteResult<Vec<u8>> {
        if added.is_empty() {
            return Ok(content);
        }
        let parts = [
            self.opening().encode()?,
            content,
            self.closing().encode()?,
            added.encode()?,
        ];
        Ok(parts.concat())
    }
}
