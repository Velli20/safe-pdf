//! Collection of the objects a rewritten document needs.

use std::collections::{BTreeMap, VecDeque};

use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    stream::StreamObject,
};

use crate::{
    edited_objects::EditedObjects, error::WriteResult, file_writer::DocumentRoots,
    object_ref::ObjectRef, object_store::ObjectStore,
};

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

/// Copies objects along with everything they refer to, numbering them anew.
pub(crate) struct ObjectCopier<'a> {
    /// The document copied from.
    source: EditedObjects<'a>,
    /// The copies.
    copies: ObjectStore,
    /// The new objects by their old numbers.
    renumbered: BTreeMap<u32, ObjectId>,
    /// The objects referred to but not copied yet. A queue rather than recursion, since
    /// chains of references can be as long as the document.
    pending: VecDeque<PendingCopy<'a>>,
}

impl<'a> ObjectCopier<'a> {
    /// Creates a copier of objects in `source`.
    pub(crate) fn new(source: EditedObjects<'a>) -> Self {
        Self {
            source,
            copies: ObjectStore::default(),
            renumbered: BTreeMap::new(),
            pending: VecDeque::new(),
        }
    }

    /// Copies the objects reachable from `roots`.
    ///
    /// # Errors
    /// Fails when no object numbers are left.
    pub(crate) fn copy(mut self, roots: DocumentRoots) -> WriteResult<CopiedDocument> {
        let catalog = match self.renumber(roots.catalog.id())? {
            Some(catalog) => ObjectRef::from_id(catalog),
            None => self.copies.reserve()?,
        };
        let information = match roots.information {
            Some(information) => self.renumber(information.id())?.map(ObjectRef::from_id),
            None => None,
        };
        while let Some(PendingCopy { target, value }) = self.pending.pop_front() {
            let copy = self.copy_value(value)?;
            self.copies.replace(target, copy);
        }
        Ok(CopiedDocument {
            objects: self.copies,
            roots: DocumentRoots {
                catalog,
                information,
            },
        })
    }

    /// The new object for the old object `id`, or `None` when there is no such object or it
    /// is null.
    fn renumber(&mut self, id: ObjectId) -> WriteResult<Option<ObjectId>> {
        if let Some(target) = self.renumbered.get(&id.number) {
            return Ok(Some(*target));
        }
        let value = match self.source.get(id.number) {
            None | Some(ObjectVariant::Null) => return Ok(None),
            Some(value) => value,
        };
        let target = self.copies.allocate()?;
        self.renumbered.insert(id.number, target);
        self.pending.push_back(PendingCopy { target, value });
        Ok(Some(target))
    }

    /// Copies a value, with the references in it renumbered.
    fn copy_value(&mut self, value: &ObjectVariant) -> WriteResult<ObjectVariant> {
        Ok(match value {
            ObjectVariant::Reference(id) => self
                .renumber(*id)?
                .map_or(ObjectVariant::Null, ObjectVariant::Reference),
            ObjectVariant::Array(values) => ObjectVariant::Array(
                values
                    .iter()
                    .map(|value| self.copy_value(value))
                    .collect::<WriteResult<_>>()?,
            ),
            ObjectVariant::Dictionary(dictionary) => {
                ObjectVariant::Dictionary(self.copy_entries(dictionary.iter())?)
            }
            ObjectVariant::Stream(stream) => ObjectVariant::Stream(self.copy_stream(stream)?),
            value => value.clone(),
        })
    }

    /// Copies the entries of a dictionary.
    fn copy_entries<'entry>(
        &mut self,
        entries: impl Iterator<Item = (&'entry [u8], &'entry ObjectVariant)>,
    ) -> WriteResult<Dictionary> {
        entries
            .map(|(key, value)| Ok((key, self.copy_value(value)?)))
            .collect()
    }

    /// Copies a stream. The entries that will not be written, because they describe how the
    /// data was stored, are left out along with the objects only they refer to.
    fn copy_stream(&mut self, stream: &StreamObject) -> WriteResult<StreamObject> {
        let decoded = stream.filters_applied();
        let entries = stream.dictionary.iter().filter(|(key, _)| match *key {
            b"Length" => false,
            b"Filter" | b"DecodeParms" => !decoded,
            _ => true,
        });
        let dictionary = self.copy_entries(entries)?;
        let data = stream.shared_data();
        Ok(if decoded {
            StreamObject::new(0, 0, dictionary, data)
        } else {
            StreamObject::new_encoded(0, 0, dictionary, data)
        })
    }
}
