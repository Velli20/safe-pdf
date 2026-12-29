//! Existing content with changes to some of its objects.

use std::{
    collections::{BTreeMap, BTreeSet},
    mem,
    ops::Range,
};

use pdf_content_stream_operators::{
    marked_content_operators::{BeginMarkedContentWithProps, MarkedContentProperties},
    variants::PdfOperatorVariant,
};
use pdf_object_reader::pdf_name::PdfName;
use pdf_page_content::{PageContent, PageObject, PageObjectKind};

use crate::{
    content_builder::ContentBuilder,
    content_patch::ContentPatch,
    content_sections::{ContentSections, MarkedSection},
    drawing_order::ObjectChanges,
    error::{WriteError, WriteResult},
    object_edit::{ImageReplacement, ObjectEdit},
    operator_encoder::OperatorEncoder,
    state_trail::{StateTrail, TrailLevel},
    text_rewriter::{RewriteContext, TextRewriter},
};

/// Content that takes the place of some operators.
struct Replacement {
    /// The operators replaced.
    operators: Range<usize>,
    /// The new operators.
    content: ContentBuilder,
}

/// An object drawn elsewhere than where it was.
struct Drawing<'a> {
    /// The object.
    object: &'a PageObject,
    /// The changes to it.
    edit: &'a ObjectEdit,
    /// Whether the original stays.
    is_copy: bool,
}

/// Rewrites the content of a page, keeping the operators that do not change.
pub(crate) struct ContentRewriter<'a, 'context> {
    /// The content before the changes.
    content: &'a PageContent,
    /// What new operators use.
    context: RewriteContext<'context>,
    /// The new parts, by the first operator each replaces.
    replacements: BTreeMap<usize, Replacement>,
    /// What is drawn between the existing operators, by the one it precedes.
    insertions: BTreeMap<usize, ContentBuilder>,
    /// Whether the content now returns to the graphics state it started in.
    undoes_effects: bool,
}

impl<'a, 'context> ContentRewriter<'a, 'context> {
    /// Starts without changes to `content`.
    pub(crate) fn new(content: &'a PageContent, context: RewriteContext<'context>) -> Self {
        Self {
            content,
            context,
            replacements: BTreeMap::new(),
            insertions: BTreeMap::new(),
            undoes_effects: false,
        }
    }

    /// Makes `changes`. The operators at `tagged` begin tagged content.
    ///
    /// # Errors
    /// Fails when no font can draw new text or an operand cannot be written.
    pub(crate) fn apply(
        &mut self,
        changes: &ObjectChanges,
        tagged: &BTreeSet<usize>,
    ) -> WriteResult<()> {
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
            if edit.is_deleted || !changes.moves.contains_key(id) {
                self.rewrite(object, edit)?;
            }
        }
        if changes.draws_elsewhere() {
            self.draw_elsewhere(changes, tagged)?;
        }
        Ok(())
    }

    /// Whether the content now returns to the graphics state it started in.
    pub(crate) fn undoes_effects(&self) -> bool {
        self.undoes_effects
    }

    /// Writes the changed `object` where it was.
    fn rewrite(&mut self, object: &PageObject, edit: &ObjectEdit) -> WriteResult<()> {
        self.transform_scope(object, edit)?;
        let mut patch = ContentPatch::new(&self.content.stream);
        if let PageObjectKind::Text(text) = &object.kind {
            TextRewriter::new(&mut patch, &mut self.context, object, text, edit).rewrite()?;
        } else {
            self.rewrite_graphics(&mut patch, object, edit)?;
        }
        self.replace(object.operators.clone(), patch);
        Ok(())
    }

    /// Draws moved objects and copies in their new places, and removes the moved ones from their
    /// old places together with their tags.
    fn draw_elsewhere(
        &mut self,
        changes: &ObjectChanges,
        tagged: &BTreeSet<usize>,
    ) -> WriteResult<()> {
        let content = self.content;
        let operators = &content.stream.operators;
        let sections = ContentSections::read(operators, tagged);
        let unchanged = ObjectEdit::default();
        let deleted = ObjectEdit {
            is_deleted: true,
            ..ObjectEdit::default()
        };

        let mut drawings: BTreeMap<usize, Vec<Drawing<'_>>> = BTreeMap::new();
        for (id, place) in &changes.moves {
            let object = content
                .object(*id)
                .ok_or(WriteError::UnknownPageObject(*id))?;
            let edit = changes.edits.get(id).unwrap_or(&unchanged);
            if !edit.is_deleted {
                drawings.entry(*place).or_default().push(Drawing {
                    object,
                    edit,
                    is_copy: false,
                });
            }
        }
        for copy in &changes.copies {
            let object = content
                .object(copy.object)
                .ok_or(WriteError::UnknownPageObject(copy.object))?;
            drawings.entry(operators.len()).or_default().push(Drawing {
                object,
                edit: &copy.edit,
                is_copy: true,
            });
        }

        let mut trails: BTreeMap<usize, StateTrail> = drawings
            .keys()
            .map(|place| (*place, StateTrail::before(content, *place)))
            .collect();
        // Nothing can undo changes to the state outside of all saved ones, so it gets saved.
        let is_enclosed = trails.values().any(StateTrail::is_exposed);
        if is_enclosed {
            drawings.entry(operators.len()).or_default();
            let trail = trails
                .entry(operators.len())
                .or_insert_with(|| StateTrail::before(content, operators.len()));
            // They would restore the state saved for this.
            for index in mem::take(&mut trail.unmatched_restores) {
                self.remove(index);
            }
        }
        self.undoes_effects = drawings.contains_key(&operators.len());

        for (place, trail) in trails {
            let mut patch = ContentPatch::new(&content.stream);
            let marked: Vec<&MarkedSection> = sections.marked_around(place).collect();
            if place > 0 {
                let saves = trail.saves().saturating_add(usize::from(is_enclosed));
                patch
                    .content
                    .push_repeated(&PdfOperatorVariant::EndMarkedContent, marked.len());
                patch
                    .content
                    .push_repeated(&PdfOperatorVariant::RestoreGraphicsState, saves);
            }
            let drawn = drawings.get(&place).map(Vec::as_slice).unwrap_or_default();
            self.draw_all(&mut patch, drawn, &sections)?;
            if is_enclosed && place < operators.len() {
                patch.push(PdfOperatorVariant::SaveGraphicsState);
            }
            if place > 0 && place < operators.len() {
                for level in &trail.levels {
                    if level.save.is_some() {
                        patch.push(PdfOperatorVariant::SaveGraphicsState);
                    }
                    level.repeat(&mut patch);
                }
                for section in marked {
                    patch.repeat_one(section.operators.start);
                }
            }
            self.insertions.insert(place, patch.content);
        }
        if is_enclosed && !drawings.contains_key(&0) {
            let mut opening = ContentBuilder::default();
            opening.push(PdfOperatorVariant::SaveGraphicsState);
            self.insertions.insert(0, opening);
        }

        for drawing in drawings.values().flatten() {
            if drawing.is_copy {
                continue;
            }
            self.rewrite(drawing.object, &deleted)?;
            let around = sections.marked_around(drawing.object.operators.start);
            for section in around.filter(|section| section.is_tagged) {
                for index in section.ends(operators.len()) {
                    self.remove(index);
                }
            }
        }
        Ok(())
    }

    /// Draws `drawings`, for a place where the graphics state is that of a new page. They stay in
    /// the marked content they are in, except that copies are not tagged.
    fn draw_all(
        &mut self,
        patch: &mut ContentPatch<'a>,
        drawings: &[Drawing<'_>],
        sections: &ContentSections,
    ) -> WriteResult<()> {
        let mut open: Vec<usize> = Vec::new();
        for drawing in drawings {
            let marked: Vec<usize> = sections
                .marked_around(drawing.object.operators.start)
                .filter(|section| !(drawing.is_copy && section.is_tagged))
                .map(|section| section.operators.start)
                .collect();
            let is_same = |(open, marked): &(&usize, &usize)| open == marked;
            let common = open.iter().zip(&marked).take_while(is_same).count();
            let ended = open.len().saturating_sub(common);
            patch
                .content
                .push_repeated(&PdfOperatorVariant::EndMarkedContent, ended);
            for begin in marked.iter().skip(common) {
                match self.replacements.get(begin) {
                    // It no longer states the text of what is in it.
                    Some(changed) => patch.content.extend_from_slice(changed.content.operators()),
                    None => patch.repeat_one(*begin),
                }
            }
            open = marked;
            self.draw_apart(patch, drawing.object, drawing.edit)?;
        }
        patch
            .content
            .push_repeated(&PdfOperatorVariant::EndMarkedContent, open.len());
        Ok(())
    }

    /// Draws the changed `object`, for a place where the graphics state is that of a new page.
    fn draw_apart(
        &mut self,
        patch: &mut ContentPatch<'a>,
        object: &PageObject,
        edit: &ObjectEdit,
    ) -> WriteResult<()> {
        let mut state = TrailLevel::default();
        for level in StateTrail::before(self.content, object.operators.start).levels {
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

    /// Transforms everything in the scope of `object`, if it has one.
    fn transform_scope(&mut self, object: &PageObject, edit: &ObjectEdit) -> WriteResult<()> {
        let Some(scope) = object.scope else {
            return Ok(());
        };
        let Some(matrix) = edit.transform_within(&scope.transform)? else {
            return Ok(());
        };
        let mut patch = ContentPatch::new(&self.content.stream);
        patch.repeat_one(scope.save);
        patch.push(PdfOperatorVariant::ConcatMatrix { matrix });
        self.replace(scope.save..scope.save.saturating_add(1), patch);
        Ok(())
    }

    /// Removes the text that the marked content begun by `operator` states for what it shows,
    /// which no longer fits.
    fn forget_actual_text(&mut self, operator: Option<usize>) {
        let Some(index) = operator else {
            return;
        };
        let mut patch = ContentPatch::new(&self.content.stream);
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
        self.replace(index..index.saturating_add(1), patch);
    }

    /// Writes the changed `object`, which is not text.
    fn rewrite_graphics(
        &mut self,
        patch: &mut ContentPatch<'a>,
        object: &PageObject,
        edit: &ObjectEdit,
    ) -> WriteResult<()> {
        if !edit.is_deleted {
            patch.push(PdfOperatorVariant::SaveGraphicsState);
            self.draw_graphics(patch, object, edit)?;
            patch.push(PdfOperatorVariant::RestoreGraphicsState);
        }
        if let PageObjectKind::Path(path) = &object.kind {
            leave_state(patch, object, path.clips);
        }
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

    /// Removes the existing operator `index`.
    fn remove(&mut self, index: usize) {
        let nothing = ContentPatch::new(&self.content.stream);
        self.replace(index..index.saturating_add(1), nothing);
    }

    /// Puts `patch` in the place of `operators`.
    fn replace(&mut self, operators: Range<usize>, patch: ContentPatch<'_>) {
        let replacement = Replacement {
            operators: operators.clone(),
            content: patch.content,
        };
        self.replacements.insert(operators.start, replacement);
    }

    /// Writes the new parts and what stays.
    ///
    /// # Errors
    /// Fails when an operand cannot be written.
    pub(crate) fn assemble(&self) -> WriteResult<Vec<u8>> {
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
        let end = self.content.stream.operators.len();
        self.write_kept(written..end, &mut encoder)?;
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
        let existing = &self.content.stream.operators;
        let Range { mut start, end } = operators;
        for (place, inserted) in self.insertions.range(start..=end) {
            let kept = existing.get(start..*place).unwrap_or_default();
            for operator in kept.iter().chain(inserted.operators()) {
                encoder.write(operator)?;
            }
            start = *place;
        }
        for operator in existing.get(start..end).unwrap_or_default() {
            encoder.write(operator)?;
        }
        Ok(())
    }
}

/// Writes the effects a removed path has on what follows: its clip, and any operators between
/// those that construct it.
fn leave_state(patch: &mut ContentPatch<'_>, object: &PageObject, clips: bool) {
    // The last operator paints the path.
    let construction = object.operators.start..object.operators.end.saturating_sub(1);
    if clips {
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
