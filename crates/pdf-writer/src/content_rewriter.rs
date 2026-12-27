//! Existing content with changes to some of its objects.

use std::{collections::BTreeMap, ops::Range};

use pdf_content_stream_operators::{
    marked_content_operators::{BeginMarkedContentWithProps, MarkedContentProperties},
    variants::PdfOperatorVariant,
};
use pdf_graphics::{Size, transform::Transform};
use pdf_object_reader::{object_variant::ObjectVariant, pdf_name::PdfName};
use pdf_page_content::{PageContent, PageObject, PageObjectId, PageObjectKind};

use crate::{
    content_builder::ContentBuilder,
    content_patch::{ColorUse, ContentPatch},
    error::{WriteError, WriteResult},
    image::ImageXObject,
    object_edit::{ImageFit, ImageReplacement, ObjectEdit},
    object_ref::ObjectRef,
    operator_encoder::OperatorEncoder,
    text_rewriter::{RewriteContext, TextRewriter},
};

/// Content that takes the place of some operators.
struct Replacement {
    /// The operators replaced.
    operators: Range<usize>,
    /// The new operators.
    content: ContentBuilder,
}

/// Rewrites the content of a page, keeping the operators that do not change.
pub(crate) struct ContentRewriter<'a, 'context> {
    /// The content before the changes.
    content: &'a PageContent,
    /// What new operators use.
    context: RewriteContext<'context>,
    /// The new parts, by the first operator each replaces.
    replacements: BTreeMap<usize, Replacement>,
}

impl<'a, 'context> ContentRewriter<'a, 'context> {
    /// Starts without changes to `content`.
    pub(crate) fn new(content: &'a PageContent, context: RewriteContext<'context>) -> Self {
        Self {
            content,
            context,
            replacements: BTreeMap::new(),
        }
    }

    /// The content with `edits` applied.
    ///
    /// # Errors
    /// Fails when no font can draw new text or an operand cannot be written.
    pub(crate) fn apply(
        mut self,
        edits: &'a BTreeMap<PageObjectId, ObjectEdit>,
    ) -> WriteResult<Vec<u8>> {
        for (id, edit) in edits {
            let object = self
                .content
                .object(*id)
                .ok_or(WriteError::UnknownPageObject(*id))?;
            self.transform_scope(object, edit)?;
            let mut patch = ContentPatch::new(&self.content.stream);
            if let PageObjectKind::Text(text) = &object.kind {
                if !edit.text.is_empty() {
                    self.forget_actual_text(text.actual_text);
                }
                TextRewriter::new(&mut patch, &mut self.context, object, text, edit).rewrite()?;
            } else {
                self.rewrite_graphics(&mut patch, object, edit)?;
            }
            self.replace(object.operators.clone(), patch);
        }
        self.assemble()
    }

    /// Transforms everything in the scope of `object`, if it has one.
    fn transform_scope(&mut self, object: &PageObject, edit: &ObjectEdit) -> WriteResult<()> {
        let (Some(scope), Some(transform)) = (object.scope, &edit.transform) else {
            return Ok(());
        };
        let mut patch = ContentPatch::new(&self.content.stream);
        let operators = scope.save..scope.save.saturating_add(1);
        patch.repeat(operators.clone());
        patch.push(PdfOperatorVariant::ConcatMatrix {
            matrix: in_user_space(transform, &scope.transform)?,
        });
        self.replace(operators, patch);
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
            if let (None, Some(transform)) = (object.scope, &edit.transform) {
                patch.push(PdfOperatorVariant::ConcatMatrix {
                    matrix: in_user_space(transform, &object.transform)?,
                });
            }
            if let Some(fill) = &edit.style.fill {
                patch.select_color(fill, ColorUse::Fill, self.context.resources);
            }
            if let Some(stroke) = &edit.style.stroke {
                patch.select_color(stroke, ColorUse::Stroke, self.context.resources);
            }
            match edit.image {
                Some(replacement) => self.draw_image(patch, object, replacement),
                None => patch.repeat(object.operators.clone()),
            }
            patch.push(PdfOperatorVariant::RestoreGraphicsState);
        }
        if let PageObjectKind::Path(path) = &object.kind {
            leave_state(patch, object, path.clips);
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
        if fit == ImageFit::Contain
            && let Some(size) = self.image_size(image)
        {
            let matrix = contained(size, &object.transform);
            patch.push(PdfOperatorVariant::ConcatMatrix { matrix });
        }
        let name = self.context.resources.name(image);
        patch.push(PdfOperatorVariant::InvokeXObject { name });
    }

    /// The size of `image` in pixels.
    fn image_size(&self, image: ObjectRef<ImageXObject>) -> Option<Size> {
        let ObjectVariant::Stream(stream) = self.context.assets.objects.get(image.id().number)?
        else {
            return None;
        };
        let extent = |key: &[u8]| match stream.dictionary.get(key) {
            Some(ObjectVariant::Integer(extent)) => num_traits::ToPrimitive::to_f32(extent),
            _ => None,
        };
        let size = Size::new(extent(b"Width")?, extent(b"Height")?);
        size.validate().then_some(size)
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
    fn assemble(&self) -> WriteResult<Vec<u8>> {
        let existing = &self.content.stream.operators;
        let mut output = Vec::new();
        let mut encoder = OperatorEncoder::new(&mut output);
        let mut written = 0_usize;
        for (start, replacement) in &self.replacements {
            let kept = existing.get(written..*start).unwrap_or_default();
            for operator in kept.iter().chain(replacement.content.operators()) {
                encoder.write(operator)?;
            }
            written = replacement.operators.end;
        }
        for operator in existing.get(written..).unwrap_or_default() {
            encoder.write(operator)?;
        }
        Ok(output)
    }
}

/// The matrix that has the effect of `transform`, which works in page space, when it is applied
/// to a user space that `to_page` maps to page space.
fn in_user_space(transform: &Transform, to_page: &Transform) -> WriteResult<Transform> {
    let from_page = to_page
        .try_inverse()
        .map_err(|_| WriteError::UnusableTransform)?;
    let mut matrix = *to_page;
    matrix.concat(transform).concat(&from_page);
    Ok(matrix)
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
            .is_some_and(|operator| !constructs_path(operator));
        if is_state {
            patch.repeat(index..index.saturating_add(1));
        }
    }
}

/// Whether `operator` adds to the current path.
fn constructs_path(operator: &PdfOperatorVariant) -> bool {
    matches!(
        operator,
        PdfOperatorVariant::MoveTo { .. }
            | PdfOperatorVariant::LineTo { .. }
            | PdfOperatorVariant::CurveTo { .. }
            | PdfOperatorVariant::CurveToV { .. }
            | PdfOperatorVariant::CurveToY { .. }
            | PdfOperatorVariant::Rectangle { .. }
            | PdfOperatorVariant::ClosePath
    )
}

/// The matrix that shrinks the unit square, which `to_page` maps to the place of an image, so
/// that an image of `size` keeps its proportions in the middle of it.
fn contained(size: Size, to_page: &Transform) -> Transform {
    let place = to_page.axis_scales();
    let scale = (place.width / size.width).min(place.height / size.height);
    let width = scale * size.width / place.width;
    let height = scale * size.height / place.height;
    if !width.is_finite() || !height.is_finite() {
        return Transform::identity();
    }
    Transform::from_row(
        width,
        0.0,
        0.0,
        height,
        (1.0 - width) / 2.0,
        (1.0 - height) / 2.0,
    )
}
