//! Existing objects of a page, written again with changes.

use pdf_content_stream::ContentStream;
use pdf_content_stream_operators::variants::PdfOperatorVariant;
use pdf_page_content::{PageObject, PageObjectKind};

use crate::{
    content_patch::ContentPatch,
    error::WriteResult,
    object_edit::{ImageReplacement, ObjectEdit},
    state_trail::{StateTrail, TrailLevel},
    text_rewriter::{RewriteContext, TextRewriter},
};

/// Writes the operators that draw objects of existing content.
pub(crate) struct ObjectWriter<'a, 'context> {
    /// The existing content.
    stream: &'a ContentStream,
    /// What new operators use.
    context: RewriteContext<'context>,
}

impl<'a, 'context> ObjectWriter<'a, 'context> {
    /// Prepares to write objects of `stream`.
    pub(crate) fn new(stream: &'a ContentStream, context: RewriteContext<'context>) -> Self {
        Self { stream, context }
    }

    /// Starts new operators for a part of the content.
    pub(crate) fn patch(&self) -> ContentPatch<'a> {
        ContentPatch::new(self.stream)
    }

    /// The operators that draw the changed `object` where it was.
    ///
    /// # Errors
    /// Fails when no font can draw new text or the object cannot be transformed.
    pub(crate) fn redraw(
        &mut self,
        object: &PageObject,
        edit: &ObjectEdit,
    ) -> WriteResult<ContentPatch<'a>> {
        let mut patch = self.patch();
        if let PageObjectKind::Text(text) = &object.kind {
            TextRewriter::new(&mut patch, &mut self.context, object, text, edit).rewrite()?;
            return Ok(patch);
        }
        patch.push(PdfOperatorVariant::SaveGraphicsState);
        self.draw_graphics(&mut patch, object, edit)?;
        patch.push(PdfOperatorVariant::RestoreGraphicsState);
        leave_state(&mut patch, object);
        Ok(patch)
    }

    /// The operators that take the place of the removed `object`.
    pub(crate) fn remove(&mut self, object: &PageObject) -> ContentPatch<'a> {
        let mut patch = self.patch();
        if let PageObjectKind::Text(text) = &object.kind {
            let edit = ObjectEdit::UNCHANGED;
            TextRewriter::new(&mut patch, &mut self.context, object, text, edit).remove();
        } else {
            leave_state(&mut patch, object);
        }
        patch
    }

    /// Draws the changed `object`, for a place where the graphics state is that of a new page.
    /// `trail` sets up the state it was drawn in.
    ///
    /// # Errors
    /// Fails when no font can draw new text or the object cannot be transformed.
    pub(crate) fn draw_apart(
        &mut self,
        patch: &mut ContentPatch<'a>,
        object: &PageObject,
        edit: &ObjectEdit,
        trail: &StateTrail,
    ) -> WriteResult<()> {
        let mut state = TrailLevel::default();
        for level in &trail.levels {
            if let Some(scope) = object.scope
                && level.save == Some(scope.save)
                && let Some(matrix) = edit.transform_within(&scope.transform)?
            {
                state.change(PdfOperatorVariant::ConcatMatrix { matrix });
            }
            state.append(level);
        }
        patch.push(PdfOperatorVariant::SaveGraphicsState);
        state.repeat(patch);
        if let PageObjectKind::Text(text) = &object.kind {
            TextRewriter::new(patch, &mut self.context, object, text, edit).draw_apart()?;
        } else {
            self.draw_graphics(patch, object, edit)?;
        }
        patch.push(PdfOperatorVariant::RestoreGraphicsState);
        Ok(())
    }

    /// Draws the changed `object`, which is not text, without returning to the state before it.
    fn draw_graphics(
        &mut self,
        patch: &mut ContentPatch<'a>,
        object: &PageObject,
        edit: &ObjectEdit,
    ) -> WriteResult<()> {
        if object.scope.is_none()
            && let Some(matrix) = edit.transform_within(&object.transform)?
        {
            patch.push(PdfOperatorVariant::ConcatMatrix { matrix });
        }
        if let Some(crop) = &edit.crop {
            patch.clip_to(crop);
        }
        patch.select_colors(&edit.style, self.context.resources);
        match edit.image {
            Some(replacement) => self.draw_image(patch, object, replacement),
            None => patch.repeat(object.operators.clone()),
        }
        Ok(())
    }

    /// Draws an image in the place of `object`.
    fn draw_image(
        &mut self,
        patch: &mut ContentPatch<'a>,
        object: &PageObject,
        replacement: ImageReplacement,
    ) {
        let ImageReplacement { image, fit } = replacement;
        let size = self.context.assets.image_size(image);
        if let Some(matrix) = fit.placement(size, &object.transform) {
            patch.push(PdfOperatorVariant::ConcatMatrix { matrix });
        }
        let name = self.context.resources.name(image);
        patch.push(PdfOperatorVariant::InvokeXObject { name });
    }
}

/// Writes the effects a path has on what follows: its clip, and any operators between
/// those that construct it.
fn leave_state(patch: &mut ContentPatch<'_>, object: &PageObject) {
    let PageObjectKind::Path(path) = &object.kind else {
        return;
    };
    // The last operator paints the path.
    let construction = object.operators.start..object.operators.end.saturating_sub(1);
    if path.clips {
        patch.repeat(construction);
        patch.push(PdfOperatorVariant::EndPath);
        return;
    }
    for index in construction {
        let is_state = patch
            .existing(index)
            .is_some_and(|operator| !operator.constructs_path());
        if is_state {
            patch.repeat_one(index);
        }
    }
}
