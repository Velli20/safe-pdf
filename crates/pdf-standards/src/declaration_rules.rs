//! Checks of what a document declares for readers that rely on its tags.

use pdf_object_reader::{
    ObjectReader, dictionary::Dictionary, object_variant::ObjectVariant, pdf_array::PdfArray,
    pdf_name::PdfName,
};
use pdf_object_writer::ObjectStore;

use crate::{conformance::ConformanceViolation, report::ConformanceReport};

/// Checks the catalog and the pages.
pub(crate) struct DeclarationRules<'a> {
    /// The entries of the catalog.
    pub(crate) catalog: &'a Dictionary,
    /// Reads the objects.
    pub(crate) reader: &'a ObjectReader<&'a ObjectStore>,
}

impl DeclarationRules<'_> {
    /// Adds what is wrong with the declarations to `report`.
    pub(crate) fn check(&self, report: &mut ConformanceReport) {
        report.require(
            self.declares(b"MarkInfo", b"Marked"),
            ConformanceViolation::NotDeclaredTagged,
        );
        report.require(
            !self.declares(b"MarkInfo", b"Suspects"),
            ConformanceViolation::SuspectTags,
        );
        report.require(
            self.declares(b"ViewerPreferences", b"DisplayDocTitle"),
            ConformanceViolation::HiddenTitle,
        );
        for (id, object) in self.reader.source().iter() {
            let ObjectVariant::Dictionary(entries) = object else {
                continue;
            };
            if self.is_page_with_annotations(entries) {
                let order: Option<PdfName> = self.reader.lenient(entries, b"Tabs");
                report.of(id).require(
                    order.is_some_and(|order| order.as_bytes() == b"S"),
                    ConformanceViolation::WrongTabOrder,
                );
            }
        }
    }

    /// Whether the entry `key` of the dictionary `group` in the catalog is `true`.
    fn declares(&self, group: &[u8], key: &[u8]) -> bool {
        let group: Option<Dictionary> = self.reader.lenient(self.catalog, group);
        let value: Option<bool> = group.and_then(|group| self.reader.lenient(&group, key));
        value.unwrap_or_default()
    }

    /// Whether `entries` are those of a page that lists annotations.
    fn is_page_with_annotations(&self, entries: &Dictionary) -> bool {
        let kind: Option<PdfName> = self.reader.lenient(entries, b"Type");
        if kind.is_none_or(|kind| kind.as_bytes() != b"Page") {
            return false;
        }
        let annotations: Option<PdfArray> = self.reader.lenient(entries, b"Annots");
        annotations.is_some_and(|annotations| !annotations.is_empty())
    }
}
