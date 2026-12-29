//! The pages that use an object as a resource.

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
        let mut pages = BTreeSet::new();
        let mut visited = BTreeSet::from([number]);
        let mut pending = vec![number];
        while let Some(number) = pending.pop() {
            for user in self.users.get(&number).into_iter().flatten() {
                match *user {
                    ResourceUser::Page(index) => {
                        pages.insert(index);
                    }
                    ResourceUser::Object(user) => {
                        if visited.insert(user) {
                            pending.push(user);
                        }
                    }
                }
            }
        }
        pages
    }
}
