//! Changes to the form and its fields.

use pdf_object_reader::{ObjectSource, dictionary::Dictionary, pdf_name::PdfName};

use crate::{
    change_analysis::{ChangeAnalysis, ChangedEntries},
    document_state::TRAILER,
    form_nodes::FormNode,
    signature_report::ChangeKind,
};

/// The entries that hold the value of a field, or show it.
const VALUE_ENTRIES: [&[u8]; 6] = [b"AP", b"AS", b"I", b"M", b"RV", b"V"];

/// The entries that hold the value of a field or its appearance, and can lead to other objects.
const VALUE_PARTS: [&[u8]; 3] = [b"AP", b"RV", b"V"];

/// How many levels of the default resources can grow: themselves and each category.
const RESOURCE_LEVELS: usize = 2;

impl<O: ObjectSource, N: ObjectSource> ChangeAnalysis<'_, O, N> {
    /// Compares the form, then each field and widget.
    pub(crate) fn compare_form(&mut self) {
        let catalog = self.new.state.trailer.reference(b"Root");
        let catalog = catalog.map_or(TRAILER, |catalog| catalog.number);
        let catalog_entries = self.new.catalog.clone();
        self.explain_container(catalog, b"AcroForm", &catalog_entries);
        let owner = catalog_entries.reference(b"AcroForm");
        let owner = owner.map_or(catalog, |form| form.number);

        let old = self
            .old
            .state
            .reader
            .lenient(&self.old.catalog, b"AcroForm");
        let new = self.new.state.reader.lenient(&catalog_entries, b"AcroForm");
        self.compare_form_entries(owner, &old.unwrap_or_default(), &new.unwrap_or_default());

        let numbers = self.old.form.nodes.keys().chain(self.new.form.nodes.keys());
        let numbers: std::collections::BTreeSet<_> = numbers.copied().collect();
        for number in numbers {
            let before = self.old.form.nodes.get(&number).cloned();
            let now = self.new.form.nodes.get(&number).cloned();
            match (before, now) {
                (Some(before), Some(now)) => self.compare_field(number, &before, &now),
                (Some(before), None) => self.report_removed_field(number, &before),
                (None, Some(now)) => self.report_added_field(number, &now),
                (None, None) => {}
            }
        }
    }

    /// Compares the entries `old` and `new` of the form, which are in the object `owner`.
    fn compare_form_entries(&mut self, owner: u32, old: &Dictionary, new: &Dictionary) {
        self.compare_members(owner, b"Fields", old, new);
        if new.get(b"DR").is_some() && !self.only_grew(owner, b"DR", old, new, RESOURCE_LEVELS) {
            self.report(ChangeKind::FormStructure, owner, None);
        }
        if new.get(b"XFA").is_some() && self.explain_entries(owner, &[b"XFA"], old, new) {
            self.report(ChangeKind::XfaForm, owner, None);
        }
        for key in ChangedEntries::between(old, new).keys {
            let kind = match key.as_slice() {
                // The fields and signatures themselves are compared.
                b"Fields" | b"SigFlags" => continue,
                b"DR" | b"XFA" if new.get(&key).is_some() => continue,
                // Without it, the fields are shown, and those are compared.
                b"NeedAppearances" | b"XFA" => ChangeKind::FormFilling,
                _ => ChangeKind::FormStructure,
            };
            self.report(kind, owner, None);
        }
    }

    /// Compares the lists of fields or widgets in the entry `key` of `owner`. The objects in
    /// them are compared separately, so this is about others and about the list.
    fn compare_members(&mut self, owner: u32, key: &[u8], old: &Dictionary, new: &Dictionary) {
        let before = self.old.list(old, key);
        let now = self.new.list(new, key);
        self.explain_container(owner, key, new);
        let has_direct = before
            .iter()
            .chain(&now)
            .any(|node| node.number().is_none());
        if has_direct && before != now {
            self.report(ChangeKind::FormStructure, owner, None);
        }
    }

    /// Compares the field, group or widget in the object `number`.
    fn compare_field(&mut self, number: u32, before: &FormNode, now: &FormNode) {
        self.explain(number);
        self.compare_members(number, b"Kids", &before.entries, &now.entries);
        let is_signed = before.is_signature() && self.has_value(&before.entries);
        let name = Some(now.name.as_str());
        let is_filled = self.explain_entries(number, &VALUE_PARTS, &before.entries, &now.entries);

        let changed = ChangedEntries::between(&before.entries, &now.entries).keys;
        let (values, others): (Vec<_>, Vec<_>) = changed
            .iter()
            .filter(|key| key.as_slice() != b"Kids")
            .partition(|key| VALUE_ENTRIES.contains(&key.as_slice()));
        if !others.is_empty() {
            self.report(ChangeKind::FormStructure, number, name);
        }
        if !is_filled && values.is_empty() {
            return;
        }
        let kind = match (is_signed, now.is_signature()) {
            (true, _) => ChangeKind::Signature,
            (false, true) => self.signing_kind(&now.entries),
            (false, false) => ChangeKind::FormFilling,
        };
        self.report(kind, number, name);
    }

    /// Reports that the field, group or widget `node` was removed.
    fn report_removed_field(&mut self, number: u32, node: &FormNode) {
        let is_signed = node.is_signature() && self.has_value(&node.entries);
        let kind = if is_signed {
            ChangeKind::Signature
        } else {
            ChangeKind::FormStructure
        };
        self.report(kind, number, Some(&node.name));
    }

    /// Reports that the field, group or widget `node` was added.
    fn report_added_field(&mut self, number: u32, node: &FormNode) {
        if self.old.referrers.contains_key(&number) {
            // Something referred to it before it was a field.
            self.report(ChangeKind::FormStructure, number, Some(&node.name));
            return;
        }
        self.explain(number);
        let keys: Vec<_> = node.entries.keys().collect();
        self.explain_entries(number, &keys, &Dictionary::default(), &node.entries);
        let kind = if node.is_signature() {
            self.signing_kind(&node.entries)
        } else {
            ChangeKind::FormStructure
        };
        self.report(kind, number, Some(&node.name));
    }

    /// Whether the field with the entries `field` had a value before.
    fn has_value(&self, field: &Dictionary) -> bool {
        let value: Option<Dictionary> = self.old.state.reader.lenient(field, b"V");
        value.is_some()
    }

    /// What adding the value of the signature field with the entries `field` is.
    fn signing_kind(&self, field: &Dictionary) -> ChangeKind {
        let reader = &self.new.state.reader;
        let value: Option<Dictionary> = reader.lenient(field, b"V");
        let kind: Option<PdfName> = value.and_then(|value| reader.lenient(&value, b"Type"));
        match kind.as_ref().map(PdfName::as_bytes) {
            Some(b"DocTimeStamp") => ChangeKind::ValidationData,
            _ => ChangeKind::Signing,
        }
    }
}
