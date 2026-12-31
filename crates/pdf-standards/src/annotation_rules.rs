//! Checks of what annotations are and how they look.

use pdf_annotation_core::{
    NativeAnnotation, SourceAnnotation, WidgetAnnotation, metadata::AnnotationFlags,
    pdf_data::AppearanceStreams,
};
use pdf_graphics::size::Size;
use pdf_object_reader::{ObjectReader, object_variant::ObjectVariant, pdf_name::PdfName};
use pdf_object_writer::ObjectStore;
use pdf_structure::{StructureElement, StructureTree};

use crate::{
    conformance::ConformanceViolation,
    report::{ConformanceReport, ObjectReport},
};

/// Checks the annotations of a document.
pub(crate) struct AnnotationRules<'a> {
    /// The structure elements annotations belong to.
    pub(crate) tree: &'a StructureTree,
    /// Reads the annotations.
    pub(crate) reader: &'a ObjectReader<&'a ObjectStore>,
}

impl AnnotationRules<'_> {
    /// Adds what is wrong with the annotations to `report`.
    pub(crate) fn check(&self, report: &mut ConformanceReport) {
        let elements = self.tree.annotation_elements();
        for (id, object) in self.reader.source().iter() {
            if !self.is_annotation(object) {
                continue;
            }
            let mut report = report.of(id);
            let Ok(annotation) = self.reader.read_indirect(id) else {
                report.add(ConformanceViolation::MalformedAnnotation);
                continue;
            };
            CheckedAnnotation {
                annotation,
                parent: elements
                    .get(&id)
                    .and_then(|element| self.tree.element(*element).ok()),
                report,
            }
            .check();
        }
    }

    /// Whether `object` is an annotation.
    fn is_annotation(&self, object: &ObjectVariant) -> bool {
        let ObjectVariant::Dictionary(dictionary) = object else {
            return false;
        };
        let kind: Option<PdfName> = self.reader.lenient(dictionary, b"Type");
        kind.is_some_and(|kind| kind.as_bytes() == b"Annot")
    }
}

/// An annotation that is checked.
pub(crate) struct CheckedAnnotation<'a> {
    /// The annotation as it will be written.
    pub(crate) annotation: SourceAnnotation,
    /// The structure element it belongs to.
    pub(crate) parent: Option<&'a StructureElement>,
    /// Receives what is wrong.
    pub(crate) report: ObjectReport<'a>,
}

impl CheckedAnnotation<'_> {
    /// Checks the annotation against the standard of the report.
    fn check(mut self) {
        let conformance = self.report.conformance();
        self.check_flags();
        if conformance.is_archival() {
            self.check_kind();
            self.check_appearance();
        }
        if conformance.is_accessible() {
            self.check_tags();
        }
    }

    /// The flags of the annotation.
    pub(crate) fn flags(&self) -> AnnotationFlags {
        self.annotation.flags.unwrap_or_default()
    }

    /// Checks that the annotation is shown, and printed if it has to be.
    fn check_flags(&mut self) {
        let conformance = self.report.conformance();
        let is_popup = matches!(self.annotation.kind, NativeAnnotation::Popup(_));
        if conformance.is_archival() && is_popup {
            return;
        }
        let flags = self.flags();
        let is_printed = flags.contains(AnnotationFlags::PRINT) || !conformance.is_archival();
        self.report.require(
            is_printed && !flags.intersects(conformance.concealing_flags()),
            ConformanceViolation::ForbiddenAnnotationFlags,
        );
    }

    /// Checks that PDF/A allows the kind of annotation.
    fn check_kind(&mut self) {
        // Movies, sounds, screens and 3D artwork are forbidden, and are unknown kinds. If one
        // of them becomes a kind of its own, it has to be named here.
        let is_allowed = match &self.annotation.kind {
            NativeAnnotation::Unknown { .. } => false,
            NativeAnnotation::Widget(widget) => {
                self.report.require(
                    widget.action.is_none(),
                    ConformanceViolation::ForbiddenAction,
                );
                self.has_required_states(widget)
            }
            _ => true,
        };
        self.report
            .require(is_allowed, ConformanceViolation::ForbiddenAnnotation);
    }

    /// Whether `widget` has an appearance for each state if it is a button. Push buttons have
    /// no states.
    fn has_required_states(&self, widget: &WidgetAnnotation) -> bool {
        let appearance = self.annotation.appearance.as_ref();
        let normal = appearance.and_then(|appearance| appearance.normal.as_ref());
        !widget.is_button() || matches!(normal, Some(AppearanceStreams::States(_)))
    }

    /// Checks that the annotation always looks the same.
    fn check_appearance(&mut self) {
        let is_exempt = matches!(
            self.annotation.kind,
            NativeAnnotation::Popup(_) | NativeAnnotation::Link(_)
        );
        // Only an annotation without any width and height needs no appearance.
        let covers_nothing = self
            .annotation
            .rect
            .is_some_and(|rect| rect.size() == Size::default());
        self.report.require(
            self.annotation.appearance.is_some() || is_exempt || covers_nothing,
            ConformanceViolation::MissingAppearance,
        );
    }
}
