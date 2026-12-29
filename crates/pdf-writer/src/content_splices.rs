//! New operators among those of existing content.

use std::{collections::BTreeMap, ops::Range};

use pdf_content_stream_operators::variants::PdfOperatorVariant;

use crate::{
    content_builder::ContentBuilder, error::WriteResult, operator_encoder::OperatorEncoder,
};

/// Content that takes the place of some operators.
struct Replacement {
    /// The operators replaced.
    operators: Range<usize>,
    /// The new operators.
    content: ContentBuilder,
}

/// What is replaced in existing content and inserted into it.
pub(crate) struct ContentSplices<'a> {
    /// The operators of the existing content.
    existing: &'a [PdfOperatorVariant],
    /// The new parts, by the first operator each replaces.
    replacements: BTreeMap<usize, Replacement>,
    /// What is inserted, by the number of existing operators before it.
    insertions: BTreeMap<usize, ContentBuilder>,
}

impl<'a> ContentSplices<'a> {
    /// Starts without changes to the operators `existing`.
    pub(crate) fn new(existing: &'a [PdfOperatorVariant]) -> Self {
        Self {
            existing,
            replacements: BTreeMap::new(),
            insertions: BTreeMap::new(),
        }
    }

    /// Puts `content` in the place of `operators`.
    pub(crate) fn replace(&mut self, operators: Range<usize>, content: ContentBuilder) {
        let start = operators.start;
        self.replacements
            .insert(start, Replacement { operators, content });
    }

    /// Puts `content` in the place of the operator `index`.
    pub(crate) fn replace_one(&mut self, index: usize, content: ContentBuilder) {
        self.replace(index..index.saturating_add(1), content);
    }

    /// Removes the operator `index`.
    pub(crate) fn remove(&mut self, index: usize) {
        self.replace_one(index, ContentBuilder::default());
    }

    /// Inserts `content` after `position` operators.
    pub(crate) fn insert(&mut self, position: usize, content: ContentBuilder) {
        self.insertions.insert(position, content);
    }

    /// What replaces the operators from `index` on, if something does.
    pub(crate) fn replacement(&self, index: usize) -> Option<&ContentBuilder> {
        self.replacements
            .get(&index)
            .map(|replacement| &replacement.content)
    }

    /// Writes the new parts and what stays.
    ///
    /// # Errors
    /// Fails when an operand cannot be written.
    pub(crate) fn encode(&self) -> WriteResult<Vec<u8>> {
        let mut output = Vec::new();
        let mut encoder = OperatorEncoder::new(&mut output);
        let mut written = 0_usize;
        for (start, replacement) in &self.replacements {
            if *start < written {
                // What contains it is replaced already.
                continue;
            }
            self.write_kept(written..*start, &mut encoder)?;
            for operator in replacement.content.operators() {
                encoder.write(operator)?;
            }
            written = replacement.operators.end;
        }
        self.write_kept(written..self.existing.len(), &mut encoder)?;
        Ok(output)
    }

    /// Writes the existing `operators` with what is drawn before, between and after them.
    ///
    /// # Errors
    /// Fails when an operand cannot be written.
    fn write_kept(
        &self,
        operators: Range<usize>,
        encoder: &mut OperatorEncoder<'_>,
    ) -> WriteResult<()> {
        let Range { mut start, end } = operators;
        for (place, inserted) in self.insertions.range(start..=end) {
            let kept = self.existing.get(start..*place).unwrap_or_default();
            for operator in kept.iter().chain(inserted.operators()) {
                encoder.write(operator)?;
            }
            start = *place;
        }
        for operator in self.existing.get(start..end).unwrap_or_default() {
            encoder.write(operator)?;
        }
        Ok(())
    }
}
