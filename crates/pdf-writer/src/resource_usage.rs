//! The pages and objects that use an object as a resource.

use std::collections::{BTreeMap, BTreeSet};

use pdf_object_reader::object_variant::ObjectVariant;

use crate::edited_objects::EditedObjects;

/// The entry that leads from a node of a tree to the one above it, and so to unrelated objects.
const PARENT: &[u8] = b"Parent";

/// Something that refers to an object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ResourceUser {
    /// The page at this index, from its resources.
    Page(usize),
    /// The object with this number.
    Object(u32),
}

/// Which objects the resources of pages lead to, directly or through other objects.
pub(crate) struct ResourceUsage<'a> {
    /// The objects of the document.
    objects: EditedObjects<'a>,
    /// What refers to each object found, by its number.
    users: BTreeMap<u32, Vec<ResourceUser>>,
}

impl<'a> ResourceUsage<'a> {
    /// Starts without pages.
    pub(crate) fn new(objects: EditedObjects<'a>) -> Self {
        Self {
            objects,
            users: BTreeMap::new(),
        }
    }

    /// Adds the page at `index` with its `resources`, including inherited ones.
    pub(crate) fn add_page(&mut self, index: usize, resources: &ObjectVariant) {
        let mut found = Vec::new();
        self.add_references(ResourceUser::Page(index), resources, &mut found);
        while let Some(number) = found.pop() {
            if let Some(object) = self.objects.get(number) {
                self.add_references(ResourceUser::Object(number), object, &mut found);
            }
        }
    }

    /// Notes what `value`, which belongs to `user`, refers to. Objects that were not known are
    /// added to `found`.
    fn add_references(&mut self, user: ResourceUser, value: &ObjectVariant, found: &mut Vec<u32>) {
        let mut pending = vec![value];
        while let Some(value) = pending.pop() {
            let entries = match value {
                ObjectVariant::Reference(id) => {
                    let users = self.users.entry(id.number).or_default();
                    if users.is_empty() {
                        found.push(id.number);
                    }
                    users.push(user);
                    continue;
                }
                ObjectVariant::Array(values) => {
                    pending.extend(values.iter());
                    continue;
                }
                ObjectVariant::Dictionary(entries) => entries,
                ObjectVariant::Stream(stream) => &stream.dictionary,
                _ => continue,
            };
            let entries = entries.iter().filter(|(key, _)| *key != PARENT);
            pending.extend(entries.map(|(_, value)| value));
        }
    }

    /// The indices of the pages that lead to the object `number`.
    pub(crate) fn pages_of(&self, number: u32) -> BTreeSet<usize> {
        let users = self.users_of([number]);
        let users = users.iter().filter_map(|number| self.users.get(number));
        users
            .flatten()
            .filter_map(|user| match user {
                ResourceUser::Page(index) => Some(*index),
                ResourceUser::Object(_) => None,
            })
            .collect()
    }

    /// The numbers of the objects found.
    pub(crate) fn objects(&self) -> impl Iterator<Item = u32> {
        self.users.keys().copied()
    }

    /// The objects `numbers` and those that lead to them.
    pub(crate) fn users_of(&self, numbers: impl IntoIterator<Item = u32>) -> BTreeSet<u32> {
        let mut visited: BTreeSet<u32> = numbers.into_iter().collect();
        let mut pending: Vec<u32> = visited.iter().copied().collect();
        while let Some(number) = pending.pop() {
            for user in self.users.get(&number).into_iter().flatten() {
                if let ResourceUser::Object(user) = *user
                    && visited.insert(user)
                {
                    pending.push(user);
                }
            }
        }
        visited
    }
}
