//! Changes to the trailer and the catalog.

use pdf_object_reader::{ObjectSource, dictionary::Dictionary};

use crate::{
    change_analysis::{ChangeAnalysis, ChangedEntries},
    document_state::TRAILER,
    signature_report::ChangeKind,
};

impl<O: ObjectSource, N: ObjectSource> ChangeAnalysis<'_, O, N> {
    /// Compares what the trailers lead to.
    pub(crate) fn compare_trailer(&mut self) {
        let (old, new) = (
            self.old.state.trailer.clone(),
            self.new.state.trailer.clone(),
        );
        if old.get(b"Root") != new.get(b"Root") {
            self.report(ChangeKind::Document, TRAILER, None);
        }
        if self.explain_entries(TRAILER, &[b"Encrypt"], &old, &new) {
            self.report(ChangeKind::Encryption, TRAILER, None);
        }
        if self.explain_entries(TRAILER, &[b"Info"], &old, &new) {
            self.report(ChangeKind::Metadata, TRAILER, None);
        }
    }

    /// Compares the entries of the catalog. The form and the pages follow separately.
    pub(crate) fn compare_catalog(&mut self) {
        let (old, new) = (self.old.catalog.clone(), self.new.catalog.clone());
        let root = self.new.state.trailer.reference(b"Root");
        let catalog = root.map_or(TRAILER, |root| root.number);
        self.explain(catalog);

        self.compare_part(catalog, b"DSS", ChangeKind::ValidationData, &old, &new);
        self.compare_part(catalog, b"Metadata", ChangeKind::Metadata, &old, &new);
        for key in ChangedEntries::between(&old, &new).keys {
            let kind = match key.as_slice() {
                b"DSS" | b"Metadata" | b"AcroForm" => continue,
                // Declares what the validation data are an extension of.
                b"Extensions" if new.get(b"DSS").is_some() => {
                    self.explain_entries(catalog, &[b"Extensions"], &old, &new);
                    ChangeKind::ValidationData
                }
                b"StructTreeRoot" | b"MarkInfo" => ChangeKind::LogicalStructure,
                b"Pages" => ChangeKind::PageOrder,
                _ => ChangeKind::Document,
            };
            self.report(kind, catalog, None);
        }
    }

    /// Reports a change of the kind `kind` when the entry `key` of the catalog, or something it
    /// leads to, differs.
    fn compare_part(
        &mut self,
        catalog: u32,
        key: &[u8],
        kind: ChangeKind,
        old: &Dictionary,
        new: &Dictionary,
    ) {
        if self.explain_entries(catalog, &[key], old, new) {
            self.report(kind, catalog, None);
        }
    }
}
