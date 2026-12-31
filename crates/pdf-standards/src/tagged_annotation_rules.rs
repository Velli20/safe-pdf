//! Checks of the place of annotations in the logical structure and of their descriptions.

use pdf_annotation_core::{NativeAnnotation, metadata::AnnotationFlags};
use pdf_object_reader::text_string;
use pdf_structure::{StructureElement, StructureRole};

use crate::{
    annotation_rules::CheckedAnnotation,
    conformance::{Conformance, ConformanceViolation},
};

impl CheckedAnnotation<'_> {
    /// Checks that the annotation can be reached and read out, unless it is never shown or
    /// only shows the text of another one.
    pub(crate) fn check_tags(&mut self) {
        let is_popup = matches!(self.annotation.kind, NativeAnnotation::Popup(_));
        if is_popup || self.flags().contains(AnnotationFlags::HIDDEN) {
            return;
        }
        self.report
            .require(self.is_placed(), ConformanceViolation::MisplacedAnnotation);
        self.report.require(
            self.is_described(),
            ConformanceViolation::MissingAlternativeText,
        );
    }

    /// Whether the annotation is in a structure element for its kind.
    fn is_placed(&self) -> bool {
        let Some(parent) = self.parent else {
            return false;
        };
        let role = parent.role.standard();
        match &self.annotation.kind {
            NativeAnnotation::Link(_) => *role == StructureRole::Link,
            NativeAnnotation::Widget(_) => {
                let count = match self.report.conformance() {
                    Conformance::PdfUa1 => parent.content().len(),
                    _ => parent.annotation_count(),
                };
                *role == StructureRole::Form && count == 1
            }
            _ => *role == StructureRole::Annotation,
        }
    }

    /// Whether the annotation has the description its kind needs.
    fn is_described(&self) -> bool {
        let has_contents = has_text(self.annotation.contents.as_deref());
        let has_alternative_text = self
            .parent
            .is_some_and(StructureElement::has_alternative_text);
        let is_pdf_ua1 = self.report.conformance() == Conformance::PdfUa1;
        match &self.annotation.kind {
            NativeAnnotation::Widget(widget) => {
                has_text(widget.alternate_name.as_deref()) || has_contents || has_alternative_text
            }
            NativeAnnotation::Link(_) if is_pdf_ua1 => has_contents,
            _ if is_pdf_ua1 => has_contents || has_alternative_text,
            NativeAnnotation::Ink(_) => has_contents,
            NativeAnnotation::Stamp(stamp) => has_contents || stamp.name.is_some(),
            _ => true,
        }
    }
}

/// Whether `text` is a text string that is not empty.
fn has_text(text: Option<&[u8]>) -> bool {
    text.is_some_and(|text| text_string::decode(text).is_ok_and(|text| !text.is_empty()))
}
