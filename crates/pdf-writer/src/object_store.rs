//! The indirect objects of a document being written.

use std::collections::BTreeMap;

use pdf_object_reader::{object_id::ObjectId, object_variant::ObjectVariant};

use crate::{
    encode::ToPdfObject,
    error::{WriteError, WriteResult},
    object_ref::ObjectRef,
};

/// Allocates object numbers and holds the objects one save writes.
///
/// For a new document that is every object. For an edited one it is the objects added or
/// changed; the rest stay in the source document.
#[derive(Debug, Default)]
pub struct ObjectStore {
    /// The objects to write; `None` marks one reserved but not filled yet.
    objects: BTreeMap<ObjectId, Option<ObjectVariant>>,
    /// The highest object number allocated so far.
    highest_number: u32,
}

impl ObjectStore {
    /// Creates a store that numbers new objects above `highest_number`, the highest number
    /// of the document being edited.
    #[must_use]
    pub fn numbered_above(highest_number: u32) -> Self {
        Self {
            objects: BTreeMap::new(),
            highest_number,
        }
    }

    /// Allocates an object to be filled later, so that objects can refer to each other.
    ///
    /// # Errors
    /// Fails when the document has no object numbers left.
    pub fn reserve<T>(&mut self) -> WriteResult<ObjectRef<T>> {
        let number = self
            .highest_number
            .checked_add(1)
            .ok_or(WriteError::TooManyObjects)?;
        self.highest_number = number;
        let id = ObjectId::new(number, 0);
        self.objects.insert(id, None);
        Ok(ObjectRef::from_id(id))
    }

    /// Gives the reserved object `target` its value.
    ///
    /// # Errors
    /// Propagates the failure to encode `value`.
    pub fn fill<T: ToPdfObject>(&mut self, target: ObjectRef<T>, value: &T) -> WriteResult<()> {
        let mut object = value.to_pdf_object(self)?;
        object.assign_identity(target.id());
        self.replace(target.id(), object);
        Ok(())
    }

    /// Adds `value` as a new indirect object.
    ///
    /// # Errors
    /// Fails when no object numbers are left or `value` cannot be encoded.
    pub fn add<T: ToPdfObject>(&mut self, value: &T) -> WriteResult<ObjectRef<T>> {
        let target = self.reserve()?;
        self.fill(target, value)?;
        Ok(target)
    }

    /// Replaces an object of the edited document.
    pub fn replace(&mut self, id: ObjectId, object: ObjectVariant) {
        self.highest_number = self.highest_number.max(id.number);
        self.objects.insert(id, Some(object));
    }

    /// The highest object number in use, by this store or the document being edited.
    #[must_use]
    pub fn highest_number(&self) -> u32 {
        self.highest_number
    }

    /// The objects to write, in object-number order.
    ///
    /// # Errors
    /// Fails when a reserved object was never filled.
    pub fn into_objects(self) -> WriteResult<BTreeMap<ObjectId, ObjectVariant>> {
        self.objects
            .into_iter()
            .map(|(id, object)| Ok((id, object.ok_or(WriteError::UnfilledObject(id))?)))
            .collect()
    }
}
