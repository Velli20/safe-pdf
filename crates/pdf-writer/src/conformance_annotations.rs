//! Checks of what annotations are and how they look.

use pdf_annotation_core::metadata::AnnotationFlags;
use pdf_document_edit::field_ancestry::FieldAncestry;
use pdf_graphics::rect::Rect;
use pdf_object_reader::{ObjectReader, dictionary::Dictionary, pdf_name::PdfName};
use pdf_object_writer::ObjectStore;

use crate::conformance::{Conformance, ConformanceViolation, ObjectReport};

/// Checks one annotation.
pub(crate) struct AnnotationRules<'a, 'report> {
    /// Reads the objects.
    pub(crate) reader: &'a ObjectReader<&'a ObjectStore>,
    /// Receives what is wrong.
    pub(crate) report: &'a mut ObjectReport<'report>,
}

impl AnnotationRules<'_, '_> {
    /// Checks that `annotation` is of an allowed kind and always looks the same.
    pub(crate) fn check(&mut self, annotation: &Dictionary) {
        let conformance = self.report.conformance();
        let subtype: Option<PdfName> = self.reader.lenient(annotation, b"Subtype");
        let subtype = subtype.as_deref().unwrap_or_default();
        let flags: Option<i32> = self.reader.lenient(annotation, b"F");
        let flags = AnnotationFlags::from_bits_retain(flags.unwrap_or_default());
        let is_popup = subtype == b"Popup";
        if conformance == Conformance::PdfUa2 {
            let concealed = AnnotationFlags::INVISIBLE | AnnotationFlags::NO_VIEW;
            self.report.require(
                !flags.intersects(concealed),
                ConformanceViolation::ForbiddenAnnotationFlags,
            );
        }
        if !conformance.is_archival() {
            return;
        }

        let is_allowed = matches!(
            subtype,
            b"Text"
                | b"Link"
                | b"FreeText"
                | b"Line"
                | b"Square"
                | b"Circle"
                | b"Polygon"
                | b"PolyLine"
                | b"Highlight"
                | b"Underline"
                | b"Squiggly"
                | b"StrikeOut"
                | b"Stamp"
                | b"Caret"
                | b"Ink"
                | b"Popup"
                | b"Widget"
        );
        self.report
            .require(is_allowed, ConformanceViolation::ForbiddenAnnotation);
        let concealed = AnnotationFlags::INVISIBLE
            | AnnotationFlags::HIDDEN
            | AnnotationFlags::NO_VIEW
            | AnnotationFlags::TOGGLE_NO_VIEW;
        let is_shown = flags.contains(AnnotationFlags::PRINT) && !flags.intersects(concealed);
        self.report.require(
            is_shown || is_popup,
            ConformanceViolation::ForbiddenAnnotationFlags,
        );

        let appearance: Option<Dictionary> = self.reader.lenient(annotation, b"AP");
        let bounds: Option<Rect> = self.reader.lenient(annotation, b"Rect");
        let is_empty = bounds.is_some_and(|it| it.width() == 0.0 && it.height() == 0.0);
        self.report.require(
            appearance.is_some() || is_popup || is_empty || subtype == b"Link",
            ConformanceViolation::MissingAppearance,
        );
        if subtype == b"Widget" {
            self.check_widget(annotation, appearance);
        }
    }

    /// Checks what PDF/A restricts in form fields only.
    fn check_widget(&mut self, widget: &Dictionary, appearance: Option<Dictionary>) {
        self.report.require(
            widget.get(b"A").is_none(),
            ConformanceViolation::ForbiddenAction,
        );
        // Buttons need an appearance for each state, which push buttons do not have.
        let own_kind: Option<PdfName> = self.reader.lenient(widget, b"FT");
        let kind = own_kind.or_else(|| {
            FieldAncestry::above(widget, self.reader).find_map(|node| node.kind(self.reader))
        });
        let is_button = kind.is_some_and(|kind| kind.as_bytes() == b"Btn");
        let states: Option<Dictionary> =
            appearance.and_then(|appearance| self.reader.lenient(&appearance, b"N"));
        self.report.require(
            states.is_some() || !is_button,
            ConformanceViolation::ForbiddenAnnotation,
        );
    }
}
