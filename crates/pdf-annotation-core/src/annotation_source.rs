//! Accessors over the source PDF record a live annotation was adopted from.
use pdf_optional_content::OptionalContentMembership;

use crate::models::Annotation;
use crate::pdf_data::WidgetAnnotation;

impl Annotation {
    /// The source widget record, if this annotation was adopted from one.
    pub(crate) fn source_widget(&self) -> Option<&WidgetAnnotation> {
        self.source()?.widget()
    }

    /// Whether the source record carries a normal appearance stream, or is a note drawn
    /// with the generated note icon.
    pub(crate) fn has_normal_appearance(&self) -> bool {
        let Some(source) = self.source() else {
            return false;
        };
        if source.draws_note_icon() {
            return true;
        }
        source
            .appearance
            .as_ref()
            .is_some_and(|appearance| appearance.normal.is_some())
    }

    /// Optional-content membership that can hide this annotation.
    pub(crate) fn optional_content(&self) -> Option<&OptionalContentMembership> {
        self.source()?.optional_content.as_ref()
    }
}
