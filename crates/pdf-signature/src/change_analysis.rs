//! What differs between two states of a document, and whether a signature permits it.
//!
//! Every object that differs has to be explained by a kind of change. The catalog, the form with
//! its fields, the pages and the annotations are compared entry by entry. Other objects that
//! differ are explained when they belong to one of those entries, such as the appearance of a
//! field, and when nothing else referred to them before. Otherwise a new appearance could
//! replace the content of a page that uses the same object. What remains unexplained is reported
//! as not permitted.

use std::collections::BTreeSet;

use pdf_object_reader::{
    ObjectSource, dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
};

use crate::{
    document_state::{DocumentState, References, TRAILER},
    modification_policy::ModificationPolicy,
    signature_report::{ChangeKind, LaterChange, LaterChanges},
    state_roles::StateRoles,
};

/// Compares two states of a document.
pub(crate) struct ChangeAnalysis<'a, O: ObjectSource, N: ObjectSource> {
    /// The earlier state.
    pub(crate) old: StateRoles<O>,
    /// The later state.
    pub(crate) new: StateRoles<N>,
    /// The objects that differ and are part of the later state.
    changed: BTreeSet<u32>,
    /// Those that are explained.
    explained: BTreeSet<u32>,
    /// What is permitted.
    policy: &'a ModificationPolicy,
    /// The changes found.
    found: LaterChanges,
}

impl<'a, O: ObjectSource, N: ObjectSource> ChangeAnalysis<'a, O, N> {
    /// The changes from `old` to `new`, judged by `policy`.
    pub(crate) fn compare(
        old: DocumentState<O>,
        new: DocumentState<N>,
        policy: &'a ModificationPolicy,
    ) -> LaterChanges {
        let (old, new) = (StateRoles::new(old), StateRoles::new(new));
        let reachable = new.referrers.keys().copied();
        let changed = reachable
            .filter(|number| old.state.object(*number) != new.state.object(*number))
            .collect();
        let mut analysis = Self {
            old,
            new,
            changed,
            explained: BTreeSet::new(),
            policy,
            found: LaterChanges::default(),
        };
        analysis.compare_trailer();
        analysis.compare_catalog();
        analysis.compare_form();
        analysis.compare_pages();
        analysis.report_unexplained();
        analysis.found
    }

    /// Reports a change of the kind `kind` to the object `number`, which is about `field` if it
    /// is about one.
    pub(crate) fn report(&mut self, kind: ChangeKind, number: u32, field: Option<&str>) {
        self.found.add(LaterChange {
            kind,
            permission: self.policy.judge(kind, field),
            field: field.map(str::to_owned),
            object: (number != TRAILER).then(|| ObjectId::new(number, 0)),
        });
    }

    /// Whether the object `number` differs.
    pub(crate) fn is_changed(&self, number: u32) -> bool {
        self.changed.contains(&number)
    }

    /// Marks the object `number`, whose entries are compared one by one, as explained.
    pub(crate) fn explain(&mut self, number: u32) {
        self.explained.insert(number);
    }

    /// Explains the objects that the entries `keys` of `owner` lead to and that nothing else
    /// referred to before. `old` and `new` are the entries of `owner` then and now. Returns
    /// whether any of the entries or objects differs.
    pub(crate) fn explain_entries(
        &mut self,
        owner: u32,
        keys: &[&[u8]],
        old: &Dictionary,
        new: &Dictionary,
    ) -> bool {
        let has_role = |number| self.old.has_role(number) || self.new.has_role(number);
        let old_values = keys.iter().filter_map(|key| old.get(key));
        let new_values = keys.iter().filter_map(|key| new.get(key));
        let before = self.old.reach(old_values, has_role);
        let now = self.new.reach(new_values, has_role);
        let others = old.iter().filter(|(key, _)| !keys.contains(key));
        let others = References::in_values(others.map(|(_, value)| value));

        let mut has_change = keys.iter().any(|key| old.get(key) != new.get(key));
        for number in now {
            if !self.changed.contains(&number) {
                continue;
            }
            let referrers = self.old.referrers.get(&number).into_iter().flatten();
            let is_own = !others.numbers.contains(&number)
                && referrers
                    .into_iter()
                    .all(|referrer| *referrer == owner || before.contains(referrer));
            if is_own {
                self.explained.insert(number);
                has_change = true;
            }
        }
        has_change
    }

    /// Explains the object that the entry `key` of `owner` refers to, if nothing else referred
    /// to it before. Its contents are compared by the caller.
    pub(crate) fn explain_container(&mut self, owner: u32, key: &[u8], new: &Dictionary) {
        let Some(container) = new.reference(key) else {
            return;
        };
        let referrers = self.old.referrers.get(&container.number);
        if referrers.is_none_or(|referrers| referrers.iter().all(|referrer| *referrer == owner)) {
            self.explained.insert(container.number);
        }
    }

    /// Whether the dictionary `new` has everything that `old` has, and everything in it is as
    /// before. Dictionaries within it are allowed to grow too, down to `depth` levels. Explains
    /// what was added and the objects that grew.
    pub(crate) fn only_grew(
        &mut self,
        owner: u32,
        key: &[u8],
        old: &Dictionary,
        new: &Dictionary,
        depth: usize,
    ) -> bool {
        if old.get(key).is_none() {
            self.explain_entries(owner, &[key], old, new);
            return true;
        }
        let is_container_changed = new
            .reference(key)
            .is_some_and(|container| self.is_changed(container.number));
        if old.get(key) == new.get(key) && !is_container_changed && depth == 0 {
            return true;
        }
        let before: Option<Dictionary> = self.old.state.reader.lenient(old, key);
        let now: Option<Dictionary> = self.new.state.reader.lenient(new, key);
        let (Some(before), Some(now)) = (before, now) else {
            return false;
        };
        let holder = new
            .reference(key)
            .map_or(owner, |container| container.number);
        let Some(inner_depth) = depth.checked_sub(1) else {
            return false;
        };
        self.explain_container(owner, key, new);
        let mut has_only_grown = true;
        for (name, _) in now.iter() {
            has_only_grown &= self.only_grew(holder, name, &before, &now, inner_depth);
        }
        has_only_grown && before.keys().all(|name| now.get(name).is_some())
    }

    /// Reports the objects that differ for no known reason.
    fn report_unexplained(&mut self) {
        let unexplained: Vec<_> = self.changed.difference(&self.explained).copied().collect();
        if unexplained.is_empty() {
            return;
        }
        let content = self.new.page_content();
        let tags = self.new.logical_structure();
        for number in unexplained {
            let kind = if content.contains(&number) {
                ChangeKind::PageContent
            } else if tags.contains(&number) {
                ChangeKind::LogicalStructure
            } else {
                ChangeKind::Document
            };
            self.report(kind, number, None);
        }
    }
}

/// The names of entries that differ between two dictionaries.
pub(crate) struct ChangedEntries {
    /// The names.
    pub(crate) keys: BTreeSet<Vec<u8>>,
}

impl ChangedEntries {
    /// Compares `old` with `new`.
    pub(crate) fn between(old: &Dictionary, new: &Dictionary) -> Self {
        let is_absent =
            |value: Option<&ObjectVariant>| value.is_none_or(|value| *value == ObjectVariant::Null);
        let keys = old.keys().chain(new.keys()).filter(|key| {
            let (before, now) = (old.get(key), new.get(key));
            before != now && !(is_absent(before) && is_absent(now))
        });
        Self {
            keys: keys.map(<[u8]>::to_vec).collect(),
        }
    }
}

impl<S: ObjectSource> StateRoles<S> {
    /// The objects that the pages draw.
    fn page_content(&self) -> BTreeSet<u32> {
        let mut content = self.page_nodes.clone();
        for page in &self.page_nodes {
            let mut entries = self.state.entries(*page);
            entries.take(b"Annots");
            let values = entries.iter().map(|(_, value)| value);
            content.extend(self.reach(values, |number| self.has_role(number)));
        }
        content
    }

    /// The objects of the tags.
    fn logical_structure(&self) -> BTreeSet<u32> {
        let root = self.catalog.get(b"StructTreeRoot");
        self.reach(root, |number| self.has_role(number))
    }
}
