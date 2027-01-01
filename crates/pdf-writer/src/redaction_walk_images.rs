//! The images and forms that a content stream draws, without what is removed.

use pdf_graphics::{ConvexArea, quad::Quad, rect::Rect};
use pdf_object_reader::{
    object_id::ObjectId, object_variant::ObjectVariant, pdf_name::PdfName, stream::StreamObject,
};
use pdf_page_content::{PageObject, PageObjectKind};

use crate::{
    error::WriteResult,
    redaction_content::RedactedPart,
    redaction_images::{ImageOverwriter, areas_in_image},
    redaction_report::RedactionProblem,
    redaction_tree::PartKind,
    redaction_uses::ContentUse,
    redaction_walk::ContentWalk,
    resource_builder::ResourceCategory,
};

impl ContentWalk<'_> {
    /// Draws what is left of the image or form `name`. Returns whether anything is.
    pub(crate) fn draw_external(&mut self, index: usize, name: &mut PdfName) -> WriteResult<bool> {
        let Some(object) = self.painted.get(&index).copied() else {
            // It is not known what it draws, if anything.
            return Ok(false);
        };
        if self.is_removed(object) {
            return Ok(false);
        }
        let part = self.parts.get(&index).copied();
        if let Some(part) = part.filter(|part| part.kind == PartKind::Form) {
            self.draw_form(object, part, name);
            return Ok(true);
        }
        let covering = match object.kind {
            PageObjectKind::Image => self.covering_image(object),
            _ => Vec::new(),
        };
        if covering.is_empty() {
            return Ok(true);
        }
        self.is_changed = true;
        self.is_covered = true;
        self.touched.insert(index);
        let image = self.node.resources.get(ResourceCategory::XObject, name);
        let Some(ObjectVariant::Reference(image)) = image else {
            return Ok(false);
        };
        let corners = unit_square(object).corners;
        let mut areas = self.targets.areas.iter();
        let is_hidden = areas.any(|area| area.contains_all(&corners));
        match areas_in_image(&covering, &object.transform).filter(|_| !is_hidden) {
            Some(areas) => Ok(self.overwrite_image(object, *image, areas, name)),
            None => {
                self.remove_image(*image)?;
                Ok(false)
            }
        }
    }

    /// Draws the form that `object` is, which became `part`.
    fn draw_form(&mut self, object: &PageObject, part: RedactedPart, name: &mut PdfName) {
        if part.has_removals {
            self.check_paint(object);
        }
        if let Some(copy) = part.copy {
            let copy = ObjectVariant::Reference(copy);
            *name = self.resources.add(ResourceCategory::XObject, copy);
        }
    }

    /// Notes that the image `image` is not drawn any more.
    fn remove_image(&mut self, image: ObjectId) -> WriteResult<()> {
        let stream: StreamObject = self.document.reader().read_indirect(image)?;
        self.findings.uses.add(ContentUse {
            object: image,
            data: vec![stream.data.clone()],
            output: Vec::new(),
            is_image: true,
            is_covered: true,
        });
        self.findings.originals.push(stream.data);
        let removed = &mut self.findings.report.removed_images;
        *removed = removed.saturating_add(1);
        Ok(())
    }

    /// Draws a copy of `image`, which `object` is, without the pixels in `areas` of it. Returns
    /// whether there is one.
    fn overwrite_image(
        &mut self,
        object: &PageObject,
        image: ObjectId,
        areas: Vec<ConvexArea>,
        name: &mut PdfName,
    ) -> bool {
        self.check_paint(object);
        let mut overwriter = ImageOverwriter {
            document: self.document,
            areas,
            findings: self.findings,
        };
        match overwriter.overwrite(image) {
            Ok(copy) => {
                let copy = ObjectVariant::Reference(copy);
                *name = self.resources.add(ResourceCategory::XObject, copy);
                let overwritten = &mut self.findings.report.overwritten_images;
                *overwritten = overwritten.saturating_add(1);
                true
            }
            Err(reason) => {
                self.findings.add_problem(RedactionProblem::Image {
                    object: self.node.object,
                    reason,
                });
                false
            }
        }
    }

    /// The areas that cover some of the image `object`.
    fn covering_image(&self, object: &PageObject) -> Vec<ConvexArea> {
        let corners = unit_square(object).corners;
        let areas = self.targets.areas.iter().chain(self.targets.image_areas);
        areas
            .filter(|area| area.overlaps(&corners))
            .cloned()
            .collect()
    }

    /// Whether the inline image that the operator `index` draws is removed. Its data is part of the
    /// content, so no part of it stays when some is covered.
    pub(crate) fn removes_inline_image(&mut self, index: usize) -> bool {
        let Some(object) = self.painted.get(&index).copied() else {
            return false;
        };
        let is_removed = self.is_removed(object) || !self.covering_image(object).is_empty();
        if is_removed {
            self.touched.insert(index);
            self.is_covered = true;
        }
        is_removed
    }
}

/// Where the image `object` is on the page.
fn unit_square(object: &PageObject) -> Quad {
    Quad::from(Rect::UNIT_RECT).transformed(&object.transform)
}
