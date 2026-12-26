//! Checks of the actions a document starts.

use pdf_object_reader::{
    ObjectReader, dictionary::Dictionary, object_variant::ObjectVariant, pdf_name::PdfName,
};

use crate::{
    conformance::{Conformance, ConformanceViolation, ObjectReport},
    object_store::ObjectStore,
};

/// Checks the actions of one object.
pub(crate) struct ActionRules<'a, 'report> {
    /// Reads the objects.
    pub(crate) reader: &'a ObjectReader<&'a ObjectStore>,
    /// Receives what is wrong.
    pub(crate) report: &'a mut ObjectReport<'report>,
}

impl ActionRules<'_, '_> {
    /// Checks the actions `dictionary` starts.
    pub(crate) fn check(&mut self, dictionary: &Dictionary) {
        if let Some(action) = self.reader.lenient(dictionary, b"A") {
            self.check_action(&action);
        }
        let triggered: Option<Dictionary> = self.reader.lenient(dictionary, b"AA");
        let Some(triggered) = triggered else {
            return;
        };
        self.report.require(
            !self.report.conformance().is_pdf_a2(),
            ConformanceViolation::ForbiddenAction,
        );
        for (event, _) in triggered.iter() {
            if let Some(action) = self.reader.lenient(&triggered, event) {
                self.check_action(&action);
            }
        }
    }

    /// Checks `action` and those that follow it.
    fn check_action(&mut self, action: &Dictionary) {
        let conformance = self.report.conformance();
        let kind: Option<PdfName> = self.reader.lenient(action, b"S");
        let kind = kind.as_deref().unwrap_or_default();
        if conformance.is_archival() {
            let is_allowed = match kind {
                b"GoTo" | b"GoToR" | b"URI" | b"SubmitForm" => true,
                b"Named" => {
                    let name: Option<PdfName> = self.reader.lenient(action, b"N");
                    matches!(
                        name.as_deref(),
                        Some(b"NextPage" | b"PrevPage" | b"FirstPage" | b"LastPage")
                    )
                }
                b"JavaScript" => conformance == Conformance::PdfA4,
                _ => false,
            };
            self.report
                .require(is_allowed, ConformanceViolation::ForbiddenAction);
        }
        if conformance == Conformance::PdfUa2 && kind == b"GoTo" {
            self.report.add(ConformanceViolation::PageDestination);
        }
        match action.get(b"Next") {
            Some(ObjectVariant::Array(following)) => {
                for next in following.iter() {
                    if let Ok(next) = self.reader.read::<Dictionary>(next) {
                        self.check_action(&next);
                    }
                }
            }
            Some(ObjectVariant::Dictionary(next)) => self.check_action(next),
            _ => {}
        }
    }
}
