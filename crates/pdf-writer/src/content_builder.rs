//! Collection of the operators of one content stream.

use std::iter;

use pdf_content_stream::OperatorEncoder;
use pdf_content_stream_operators::variants::PdfOperatorVariant;
use pdf_graphics::{PaintTarget, pdf_path::PdfPath};
use pdf_structure::MarkedContent;

use crate::{
    color::{ColorSpec, SelectedColor},
    error::{WriteError, WriteResult},
    marked_page::MarkedPage,
    resource_builder::ResourceBuilder,
};

/// The operators of a content stream under construction.
#[derive(Debug, Default)]
pub(crate) struct ContentBuilder {
    /// The operators, in drawing order.
    operators: Vec<PdfOperatorVariant>,
    /// The page drawn on; `None` for content that can be drawn more than once.
    marked_page: Option<MarkedPage>,
}

impl ContentBuilder {
    /// Creates empty content, of the page `marked_page` unless it can be drawn more than once.
    pub(crate) fn new(marked_page: Option<MarkedPage>) -> Self {
        Self {
            operators: Vec::new(),
            marked_page,
        }
    }

    /// Appends an operator.
    pub(crate) fn push(&mut self, operator: PdfOperatorVariant) {
        self.operators.push(operator);
    }

    /// Whether there are no operators.
    pub(crate) fn is_empty(&self) -> bool {
        self.operators.is_empty()
    }

    /// Removes all operators after the first `count`.
    pub(crate) fn truncate(&mut self, count: usize) {
        self.operators.truncate(count);
    }

    /// The operators so far.
    pub(crate) fn operators(&self) -> &[PdfOperatorVariant] {
        &self.operators
    }

    /// The operators, without what was marked.
    pub(crate) fn into_operators(self) -> Vec<PdfOperatorVariant> {
        self.operators
    }

    /// Appends copies of `operators`.
    pub(crate) fn extend_from_slice(&mut self, operators: &[PdfOperatorVariant]) {
        self.operators.extend_from_slice(operators);
    }

    /// Appends an operator `count` times.
    pub(crate) fn push_repeated(&mut self, operator: &PdfOperatorVariant, count: usize) {
        self.operators
            .extend(iter::repeat_n(operator, count).cloned());
    }

    /// Selects `color`, naming what it uses in `resources`.
    pub(crate) fn select_color(
        &mut self,
        color: &ColorSpec,
        target: PaintTarget,
        resources: &mut ResourceBuilder,
    ) {
        let SelectedColor { space, operands } = color.select(resources);
        let [space, color] = match target {
            PaintTarget::Fill => [
                PdfOperatorVariant::SetNonStrokingColorSpace { name: space },
                PdfOperatorVariant::SetNonStrokingColor(operands),
            ],
            PaintTarget::Stroke => [
                PdfOperatorVariant::SetStrokeColorSpace { name: space },
                PdfOperatorVariant::SetStrokingColor(operands),
            ],
        };
        self.push(space);
        self.push(color);
    }

    /// Appends the operators that construct `path`.
    pub(crate) fn append_path(&mut self, path: &PdfPath) {
        PdfOperatorVariant::append_path(path, &mut self.operators);
    }

    /// Allocates a marked-content identifier, unique within the page.
    ///
    /// # Errors
    /// Fails when the content is not that of a page.
    pub(crate) fn mark(&mut self) -> WriteResult<MarkedContent> {
        self.marked_page
            .as_mut()
            .ok_or(WriteError::TaggedOutsidePage)?
            .mark()
    }

    /// What was marked so far.
    pub(crate) fn marked(&self) -> &[MarkedContent] {
        self.marked_page.as_ref().map_or(&[], |page| &page.added)
    }

    /// Writes the operators as content-stream bytes.
    ///
    /// # Errors
    /// Fails when an operand cannot be written.
    pub(crate) fn encode(&self) -> WriteResult<Vec<u8>> {
        let mut output = Vec::new();
        OperatorEncoder::new(&mut output).write_all(&self.operators)?;
        Ok(output)
    }
}
