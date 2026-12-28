//! The effects of existing content on what is drawn after it.

use std::collections::BTreeSet;

use pdf_content_stream_operators::{
    marked_content_operators::MarkedContentProperties, variants::PdfOperatorVariant,
};
use pdf_object_reader::{ObjectReader, dictionary::Dictionary};

use crate::{
    content_builder::ContentBuilder,
    edited_objects::EditedObjects,
    error::WriteResult,
    resource_builder::{ResourceBuilder, ResourceCategory},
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
    /// The operators that begin content with such an identifier or a text stated for it.
    pub(crate) tagged: BTreeSet<usize>,
}

impl ContentEffects {
    /// Finds the effects of `operators`, which use `resources`.
    pub(crate) fn read(
        operators: &[PdfOperatorVariant],
        resources: &ResourceBuilder,
        reader: &ObjectReader<EditedObjects<'_>>,
    ) -> Self {
        let mut open_saves = 0_usize;
        let mut unmatched_restores = 0_usize;
        let mut open_marked_content = 0_usize;
        let mut marked_content = BTreeSet::new();
        let mut tagged = BTreeSet::new();
        // Whether anything outside of saves and restores can change the graphics state.
        let mut is_exposed = false;
        for (index, operator) in operators.iter().enumerate() {
            match operator {
                PdfOperatorVariant::SaveGraphicsState => {
                    open_saves = open_saves.saturating_add(1);
                }
                PdfOperatorVariant::RestoreGraphicsState => match open_saves.checked_sub(1) {
                    Some(remaining) => open_saves = remaining,
                    None => unmatched_restores = unmatched_restores.saturating_add(1),
                },
                PdfOperatorVariant::BeginMarkedContent { .. } => {
                    open_marked_content = open_marked_content.saturating_add(1);
                }
                PdfOperatorVariant::BeginMarkedContentWithProps(begin) => {
                    open_marked_content = open_marked_content.saturating_add(1);
                    let properties: Option<Dictionary> = match begin.property_list() {
                        Some(MarkedContentProperties::Inline(properties)) => {
                            Some(properties.clone())
                        }
                        Some(MarkedContentProperties::Named(name)) => resources
                            .get(ResourceCategory::Properties, name)
                            .and_then(|properties| reader.read(properties).ok()),
                        None => None,
                    };
                    let Some(properties) = properties else {
                        continue;
                    };
                    let identifier: Option<u32> =
                        reader.optional(&properties, b"MCID").ok().flatten();
                    if identifier.is_some() || properties.get(b"ActualText").is_some() {
                        tagged.insert(index);
                    }
                    marked_content.extend(identifier);
                }
                PdfOperatorVariant::EndMarkedContent => {
                    open_marked_content = open_marked_content.saturating_sub(1);
                }
                _ => is_exposed |= open_saves == 0,
            }
        }
        // Content that is enclosed already does not get another pair, so that adding to a page
        // many times does not nest it ever deeper.
        let enclosing = usize::from(is_exposed || unmatched_restores > 0);
        Self {
            saves: unmatched_restores.saturating_add(enclosing),
            restores: open_saves.saturating_add(enclosing),
            marked_content_ends: open_marked_content,
            marked_content,
            tagged,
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
