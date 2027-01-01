//! Changes to pages and their annotations.

use std::collections::BTreeSet;

use pdf_object_reader::{ObjectSource, dictionary::Dictionary};

use crate::{
    change_analysis::{ChangeAnalysis, ChangedEntries},
    signature_report::ChangeKind,
    state_roles::ListedObject,
};

impl<O: ObjectSource, N: ObjectSource> ChangeAnalysis<'_, O, N> {
    /// Compares the page tree, then each page and annotation.
    pub(crate) fn compare_pages(&mut self) {
        if self.old.pages != self.new.pages {
            let changed = self.new.pages.first().copied().unwrap_or_default();
            self.report(ChangeKind::PageOrder, changed, None);
        }
        for node in self.new.page_nodes.clone() {
            if self.old.page_nodes.contains(&node) {
                self.compare_page(node);
            }
        }
        let annotations = self.new.annotations.intersection(&self.old.annotations);
        for annotation in annotations.copied().collect::<Vec<_>>() {
            // Widgets are compared as part of the form.
            let is_widget = self.old.form.nodes.contains_key(&annotation)
                || self.new.form.nodes.contains_key(&annotation);
            if !is_widget {
                self.compare_annotation(annotation);
            }
        }
    }

    /// Compares the page, or node of the page tree, in the object `number`.
    fn compare_page(&mut self, number: u32) {
        let (old, new) = (
            self.old.state.entries(number),
            self.new.state.entries(number),
        );
        self.explain(number);
        self.compare_annotation_lists(number, &old, &new);
        for key in ChangedEntries::between(&old, &new).keys {
            let kind = match key.as_slice() {
                b"Annots" => continue,
                b"Count" | b"Kids" | b"Parent" => ChangeKind::PageOrder,
                b"StructParents" | b"Tabs" => ChangeKind::LogicalStructure,
                _ => ChangeKind::PageContent,
            };
            self.report(kind, number, None);
        }
        // A list of pages can be an object of its own.
        self.explain_container(number, b"Kids", &new);
    }

    /// Compares which annotations the page `page` lists, and in which order.
    fn compare_annotation_lists(&mut self, page: u32, old: &Dictionary, new: &Dictionary) {
        let before = self.old.list(old, b"Annots");
        let now = self.new.list(new, b"Annots");
        self.explain_container(page, b"Annots", new);
        if before == now {
            return;
        }
        for member in before.iter().filter(|member| !now.contains(member)) {
            self.report_removed_annotation(page, member);
        }
        for member in now.iter().filter(|member| !before.contains(member)) {
            self.report_added_annotation(page, member);
        }
        let kept_before = before.iter().filter(|member| now.contains(member));
        let kept_now = now.iter().filter(|member| before.contains(member));
        if !kept_before.eq(kept_now) {
            self.report(ChangeKind::Annotation, page, None);
        }
    }

    /// Reports that `page` does not list `member` any more.
    fn report_removed_annotation(&mut self, page: u32, member: &ListedObject) {
        let number = member.number().unwrap_or(page);
        match self.old.form.nodes.get(&number) {
            // It is still a field, which is not shown any more.
            Some(widget) => {
                let name = widget.name.clone();
                self.report(ChangeKind::FormStructure, number, Some(&name));
            }
            None => self.report(ChangeKind::Annotation, number, None),
        }
    }

    /// Reports that `page` lists `member`, which it did not before.
    fn report_added_annotation(&mut self, page: u32, member: &ListedObject) {
        let Some(number) = member.number() else {
            self.report(ChangeKind::Annotation, page, None);
            return;
        };
        if let Some(widget) = self.old.form.nodes.get(&number) {
            let name = widget.name.clone();
            self.report(ChangeKind::FormStructure, number, Some(&name));
            return;
        }
        if self.new.form.nodes.contains_key(&number) {
            // Adding the field is reported already.
            return;
        }
        self.report(ChangeKind::Annotation, number, None);
        if self.old.referrers.contains_key(&number) {
            // Something else referred to the object before.
            return;
        }
        self.explain(number);
        self.explain_annotation(number, &Dictionary::default());
    }

    /// Compares the annotation in the object `number`.
    fn compare_annotation(&mut self, number: u32) {
        self.explain(number);
        let old = self.old.state.entries(number);
        if self.explain_annotation(number, &old) {
            self.report(ChangeKind::Annotation, number, None);
        }
    }

    /// Explains what belongs to the annotation `number`, which had the entries `old`. Returns
    /// whether anything in it differs.
    fn explain_annotation(&mut self, number: u32, old: &Dictionary) -> bool {
        let new = self.new.state.entries(number);
        let keys: BTreeSet<_> = old.keys().chain(new.keys()).collect();
        let keys: Vec<_> = keys.into_iter().collect();
        self.explain_entries(number, &keys, old, &new)
    }
}
