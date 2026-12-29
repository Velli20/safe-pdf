//! Existing content with changes to some of its objects.

use pdf_content_stream_operators::{
    marked_content_operators::{BeginMarkedContentWithProps, MarkedContentProperties},
    variants::PdfOperatorVariant,
};
use pdf_object_reader::pdf_name::PdfName;
use pdf_page_content::{PageContent, PageObject, PageObjectKind};

use crate::{
    content_sections::ContentSections,
    content_splices::ContentSplices,
    error::{WriteError, WriteResult},
    object_changes::ObjectChanges,
    object_edit::ObjectEdit,
    object_relocation::ObjectRelocation,
    object_writer::ObjectWriter,
    text_rewriter::RewriteContext,
};

/// Content after the changes to it.
pub(crate) struct RewrittenContent {
    /// The encoded operators.
    pub(crate) bytes: Vec<u8>,
    /// Whether it returns to the graphics state it started in.
    pub(crate) returns_to_start: bool,
}

/// Rewrites the content of a page, keeping the operators that do not change.
pub(crate) struct ContentRewriter<'a, 'context> {
    /// The content before the changes.
    content: &'a PageContent,
    /// Its parts.
    sections: &'a ContentSections,
    /// Writes the changed objects.
    writer: ObjectWriter<'a, 'context>,
    /// The new operators so far.
    splices: ContentSplices<'a>,
}

impl<'a, 'context> ContentRewriter<'a, 'context> {
    /// Prepares to change `content`, which has these `sections`.
    pub(crate) fn new(
        content: &'a PageContent,
        sections: &'a ContentSections,
        context: RewriteContext<'context>,
    ) -> Self {
        Self {
            content,
            sections,
            writer: ObjectWriter::new(&content.stream, context),
            splices: ContentSplices::new(&content.stream.operators),
        }
    }

    /// The content with `changes`.
    ///
    /// # Errors
    /// Fails when no font can draw new text or an operand cannot be written.
    pub(crate) fn rewrite(mut self, changes: &'a ObjectChanges) -> WriteResult<RewrittenContent> {
        for (id, edit) in &changes.edits {
            let object = self
                .content
                .object(*id)
                .ok_or(WriteError::UnknownPageObject(*id))?;
            if let PageObjectKind::Text(text) = &object.kind
                && !edit.text.is_empty()
            {
                self.forget_actual_text(text.actual_text);
            }
            if edit.is_deleted {
                let removed = self.writer.remove(object);
                self.splices
                    .replace(object.operators.clone(), removed.content);
            } else if !changes.moves.contains_key(id) {
                self.transform_scope(object, edit)?;
                let redrawn = self.writer.redraw(object, edit)?;
                self.splices
                    .replace(object.operators.clone(), redrawn.content);
            }
        }
        let mut returns_to_start = false;
        if changes.draws_elsewhere() {
            let relocation = ObjectRelocation::new(self.content, self.sections, changes)?;
            relocation.write(&mut self.writer, &mut self.splices)?;
            returns_to_start = relocation.returns_to_start();
        }
        Ok(RewrittenContent {
            bytes: self.splices.encode()?,
            returns_to_start,
        })
    }

    /// Transforms everything in the scope of `object`, if it has one.
    fn transform_scope(&mut self, object: &PageObject, edit: &ObjectEdit) -> WriteResult<()> {
        let Some(scope) = object.scope else {
            return Ok(());
        };
        let Some(matrix) = edit.transform_within(&scope.transform)? else {
            return Ok(());
        };
        let mut patch = self.writer.patch();
        patch.repeat_one(scope.save);
        patch.push(PdfOperatorVariant::ConcatMatrix { matrix });
        self.splices.replace_one(scope.save, patch.content);
        Ok(())
    }

    /// Removes the text that the marked content begun by `operator` states for what it shows,
    /// which no longer fits.
    fn forget_actual_text(&mut self, operator: Option<usize>) {
        let Some(index) = operator else {
            return;
        };
        let mut patch = self.writer.patch();
        let Some(PdfOperatorVariant::BeginMarkedContentWithProps(begin)) = patch.existing(index)
        else {
            return;
        };
        let Some(MarkedContentProperties::Inline(properties)) = begin.property_list() else {
            return;
        };
        let mut properties = properties.clone();
        properties.take(b"ActualText");
        let begin = BeginMarkedContentWithProps::new(
            PdfName::from_bytes(begin.tag()),
            Some(MarkedContentProperties::Inline(properties)),
        );
        patch.push(PdfOperatorVariant::BeginMarkedContentWithProps(begin));
        self.splices.replace_one(index, patch.content);
    }
}
