//! Copies of objects together with what they refer to.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    stream::StreamObject,
};
use pdf_object_writer::{ObjectRef, ObjectStore};

use crate::{
    edited_document::EditedPlaces, edited_objects::EditedObjects, error::WriteResult,
    file_writer::DocumentRoots,
};

/// The entries that lead to the logical structure of a document.
const STRUCTURE_ENTRIES: [&[u8]; 2] = [b"StructParent", b"StructParents"];

/// An object with a new number whose value has not been copied yet.
struct PendingCopy<'a> {
    /// The object it becomes.
    target: ObjectId,
    /// Its value, which still uses the old numbers.
    value: &'a ObjectVariant,
}

/// The objects of a rewritten document with what its trailer refers to.
pub(crate) struct CopiedDocument {
    /// The objects.
    pub(crate) objects: ObjectStore,
    /// The catalog and information dictionary among them.
    pub(crate) roots: DocumentRoots,
}

/// What happens to the objects that copied values refer to.
#[derive(Clone, Copy)]
pub(crate) enum CopyScope<'a> {
    /// They are copied as well.
    Document,
    /// They stay, except for those with an assigned copy. For copies within a document.
    Assigned,
    /// They are copied into another document. Named places of the source, which are not known
    /// there, are replaced by explicit ones, and entries for its logical structure are left out.
    Import(&'a EditedPlaces<'a>),
}

/// Copies objects along with what they refer to, numbering them anew.
pub(crate) struct ObjectCopier<'a> {
    /// The document copied from.
    source: EditedObjects<'a>,
    /// What to copy besides the values given.
    scope: CopyScope<'a>,
    /// The new objects by their old numbers; `None` for those that are left out.
    renumbered: BTreeMap<u32, Option<ObjectId>>,
    /// The numbers of the objects that stay where they are, as references to them do.
    kept: BTreeSet<u32>,
    /// The objects referred to but not copied yet. A queue rather than recursion, since
    /// chains of references can be as long as the document.
    pending: VecDeque<PendingCopy<'a>>,
}

impl<'a> ObjectCopier<'a> {
    /// Creates a copier of objects in `source`.
    pub(crate) fn new(source: EditedObjects<'a>, scope: CopyScope<'a>) -> Self {
        Self {
            source,
            scope,
            renumbered: BTreeMap::new(),
            kept: BTreeSet::new(),
            pending: VecDeque::new(),
        }
    }

    /// Makes references to the old object `id` lead to `target`, which the caller writes.
    pub(crate) fn assign(&mut self, id: ObjectId, target: ObjectId) {
        self.renumbered.insert(id.number, Some(target));
    }

    /// Leaves references to the objects `numbers` as they are, for copies within a document.
    pub(crate) fn keep(&mut self, numbers: BTreeSet<u32>) {
        self.kept = numbers;
    }

    /// Makes references to the old object `id` lead nowhere, unless it has a copy.
    pub(crate) fn leave_out(&mut self, id: ObjectId) {
        self.renumbered.entry(id.number).or_insert(None);
    }

    /// The new object for the old object `id`, if it was copied.
    pub(crate) fn copy_of(&self, id: ObjectId) -> Option<ObjectId> {
        self.renumbered.get(&id.number).copied().flatten()
    }

    /// Copies the objects reachable from `roots` into a new store.
    ///
    /// # Errors
    /// Fails when no object numbers are left.
    pub(crate) fn copy_document(mut self, roots: DocumentRoots) -> WriteResult<CopiedDocument> {
        let mut objects = ObjectStore::default();
        let catalog = match self.renumber(roots.catalog.id(), &mut objects)? {
            Some(catalog) => ObjectRef::from_id(catalog),
            None => objects.reserve()?,
        };
        let information = match roots.information {
            Some(information) => self
                .renumber(information.id(), &mut objects)?
                .map(ObjectRef::from_id),
            None => None,
        };
        self.copy_pending(&mut objects)?;
        Ok(CopiedDocument {
            objects,
            roots: DocumentRoots {
                catalog,
                information,
            },
        })
    }

    /// Copies what the values copied so far refer to into `objects`.
    ///
    /// # Errors
    /// Fails when no object numbers are left.
    pub(crate) fn copy_pending(&mut self, objects: &mut ObjectStore) -> WriteResult<()> {
        while let Some(PendingCopy { target, value }) = self.pending.pop_front() {
            let copy = self.copy_value(value, objects)?;
            objects.replace(target, copy);
        }
        Ok(())
    }

    /// The new object for the old object `id`, or `None` when it is left out, there is no such
    /// object or it is null.
    fn renumber(
        &mut self,
        id: ObjectId,
        objects: &mut ObjectStore,
    ) -> WriteResult<Option<ObjectId>> {
        if let Some(target) = self.renumbered.get(&id.number) {
            return Ok(*target);
        }
        if matches!(self.scope, CopyScope::Assigned) || self.kept.contains(&id.number) {
            return Ok(Some(id));
        }
        let value = match self.source.get(id.number) {
            None | Some(ObjectVariant::Null) => return Ok(None),
            Some(value) => value,
        };
        let target = objects.allocate()?;
        self.renumbered.insert(id.number, Some(target));
        self.pending.push_back(PendingCopy { target, value });
        Ok(Some(target))
    }

    /// Copies a value, with the references in it renumbered.
    ///
    /// # Errors
    /// Fails when no object numbers are left.
    pub(crate) fn copy_value(
        &mut self,
        value: &ObjectVariant,
        objects: &mut ObjectStore,
    ) -> WriteResult<ObjectVariant> {
        Ok(match value {
            ObjectVariant::Reference(id) => self
                .renumber(*id, objects)?
                .map_or(ObjectVariant::Null, ObjectVariant::Reference),
            ObjectVariant::Array(values) => ObjectVariant::Array(
                values
                    .iter()
                    .map(|value| self.copy_value(value, objects))
                    .collect::<WriteResult<_>>()?,
            ),
            ObjectVariant::Dictionary(dictionary) => {
                ObjectVariant::Dictionary(self.copy_dictionary(dictionary, objects)?)
            }
            ObjectVariant::Stream(stream) => {
                ObjectVariant::Stream(self.copy_stream(stream, objects)?)
            }
            value => value.clone(),
        })
    }

    /// Copies a dictionary, with the references in it renumbered.
    ///
    /// # Errors
    /// Fails when no object numbers are left.
    pub(crate) fn copy_dictionary(
        &mut self,
        dictionary: &Dictionary,
        objects: &mut ObjectStore,
    ) -> WriteResult<Dictionary> {
        let CopyScope::Import(destinations) = self.scope else {
            return self.copy_entries(dictionary.iter(), objects);
        };
        let place = destinations.place_entry(dictionary);
        // Such an action can also lead to a structure element.
        let is_go_to = dictionary.get(b"S") == Some(&ObjectVariant::name_from_bytes(b"GoTo"));
        let entries = dictionary
            .iter()
            .filter(|(key, _)| Some(*key) != place && !(is_go_to && *key == b"SD"))
            .filter(|(key, _)| !STRUCTURE_ENTRIES.contains(key));
        let mut copy = self.copy_entries(entries, objects)?;
        if let Some(key) = place
            && let Some(place) = dictionary.get(key)
            && let Some(place) = destinations.explicit(place)
        {
            copy.insert(key, self.copy_value(&ObjectVariant::Array(place), objects)?);
        }
        Ok(copy)
    }

    /// Copies the entries of a dictionary.
    fn copy_entries<'entry>(
        &mut self,
        entries: impl Iterator<Item = (&'entry [u8], &'entry ObjectVariant)>,
        objects: &mut ObjectStore,
    ) -> WriteResult<Dictionary> {
        entries
            .map(|(key, value)| Ok((key, self.copy_value(value, objects)?)))
            .collect()
    }

    /// Copies a stream. The entries that will not be written, because they describe how the
    /// data was stored, are left out along with the objects only they refer to.
    fn copy_stream(
        &mut self,
        stream: &StreamObject,
        objects: &mut ObjectStore,
    ) -> WriteResult<StreamObject> {
        let decoded = stream.filters_applied();
        let scope = self.scope;
        let entries = stream.dictionary.iter().filter(|(key, _)| match *key {
            b"Length" => false,
            b"Filter" | b"DecodeParms" => !decoded,
            key => !matches!(scope, CopyScope::Import(_)) || !STRUCTURE_ENTRIES.contains(&key),
        });
        let dictionary = self.copy_entries(entries, objects)?;
        let data = stream.shared_data();
        Ok(if decoded {
            StreamObject::new(0, 0, dictionary, data)
        } else {
            StreamObject::new_encoded(0, 0, dictionary, data)
        })
    }
}
