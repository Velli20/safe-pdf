//! The parts of a document whose changes are compared entry by entry.

use std::collections::{BTreeMap, BTreeSet};

use pdf_object_reader::{
    ObjectSource, dictionary::Dictionary, object_variant::ObjectVariant, pdf_array::PdfArray,
};

use crate::{
    document_state::{DocumentState, References},
    form_nodes::FormNodes,
};

/// A document with the objects that have a known role in it.
pub(crate) struct StateRoles<S: ObjectSource> {
    /// The document.
    pub(crate) state: DocumentState<S>,
    /// The entries of the catalog.
    pub(crate) catalog: Dictionary,
    /// The fields, groups and widgets.
    pub(crate) form: FormNodes,
    /// The pages in their order.
    pub(crate) pages: Vec<u32>,
    /// The pages and the nodes of the tree they are in.
    pub(crate) page_nodes: BTreeSet<u32>,
    /// The annotations that pages list.
    pub(crate) annotations: BTreeSet<u32>,
    /// All objects that are reachable, with those that refer to each.
    pub(crate) referrers: BTreeMap<u32, BTreeSet<u32>>,
}

impl<S: ObjectSource> StateRoles<S> {
    /// Finds the roles in `state`.
    pub(crate) fn new(state: DocumentState<S>) -> Self {
        let mut roles = Self {
            catalog: state.catalog(),
            form: FormNodes::read(&state),
            pages: Vec::new(),
            page_nodes: BTreeSet::new(),
            annotations: BTreeSet::new(),
            referrers: state.referrers(),
            state,
        };
        roles.read_pages();
        roles
    }

    /// Reads the page tree.
    fn read_pages(&mut self) {
        let root = self.catalog.reference(b"Pages");
        let mut pending: Vec<u32> = root.map(|id| id.number).into_iter().collect();
        while let Some(number) = pending.pop() {
            if !self.page_nodes.insert(number) {
                continue;
            }
            let node = self.state.entries(number);
            if node.get(b"Kids").is_some() {
                let kids = self.list(&node, b"Kids");
                pending.extend(kids.iter().rev().filter_map(ListedObject::number));
                continue;
            }
            self.pages.push(number);
            let annotations = self.list(&node, b"Annots");
            self.annotations
                .extend(annotations.iter().filter_map(ListedObject::number));
        }
    }

    /// The members of the array that the entry `key` of `entries` holds or refers to.
    pub(crate) fn list(&self, entries: &Dictionary, key: &[u8]) -> Vec<ListedObject> {
        let members: Option<PdfArray> = self.state.reader.lenient(entries, key);
        let members = members.unwrap_or_default().into_iter();
        members.map(ListedObject).collect()
    }

    /// Whether the object `number` has a role, so that its changes are found when that is
    /// examined.
    pub(crate) fn has_role(&self, number: u32) -> bool {
        let catalog = self.state.trailer.reference(b"Root");
        catalog.is_some_and(|catalog| catalog.number == number)
            || self.page_nodes.contains(&number)
            || self.annotations.contains(&number)
            || self.form.nodes.contains_key(&number)
    }

    /// The objects that `values` lead to, not going beyond those that `is_boundary` tells of.
    pub(crate) fn reach<'v>(
        &self,
        values: impl IntoIterator<Item = &'v ObjectVariant>,
        is_boundary: impl Fn(u32) -> bool,
    ) -> BTreeSet<u32> {
        let mut reached = BTreeSet::new();
        let mut pending = References::in_values(values).numbers;
        while let Some(number) = pending.pop_first() {
            if is_boundary(number) || !reached.insert(number) {
                continue;
            }
            if let Some(object) = self.state.object(number) {
                pending.extend(References::in_value(object.value()).numbers);
            }
        }
        reached
    }
}

/// A member of a list of objects, which is usually a reference.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ListedObject(pub(crate) ObjectVariant);

impl ListedObject {
    /// The number of the object, unless the list holds it directly.
    pub(crate) fn number(&self) -> Option<u32> {
        match self.0 {
            ObjectVariant::Reference(id) => Some(id.number),
            _ => None,
        }
    }
}
