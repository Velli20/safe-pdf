//! The indirect objects of a document being written.

use std::{collections::BTreeMap, convert::Infallible};

use bytes::Bytes;
use pdf_object_reader::{
    ObjectSource, dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_object::PdfObject, stream::StreamObject,
};

use crate::{
    object_numbers::ObjectNumbers,
    object_ref::ObjectRef,
    object_write_error::{ObjectWriteError, ObjectWriteResult},
    to_pdf_object::ToPdfObject,
};

/// Allocates object numbers and holds the objects one save writes.
///
/// For a new document that is every object. For an edited one it is the objects added or
/// changed; the rest stay in the source document.
///
/// A clone shares the objects, so it costs little.
#[derive(Debug, Clone, Default)]
pub struct ObjectStore {
    /// The objects to write; `None` marks one reserved but not filled yet.
    objects: BTreeMap<ObjectId, Option<PdfObject>>,
    /// The object numbers in use.
    numbers: ObjectNumbers,
}

impl ObjectStore {
    /// Creates a store that numbers new objects above `highest_number`, the highest number
    /// of the document being edited.
    #[must_use]
    pub(crate) fn numbered_above(highest_number: u32) -> Self {
        Self {
            objects: BTreeMap::new(),
            numbers: ObjectNumbers::above(highest_number),
        }
    }

    /// Creates a store that numbers new objects above those of this one, for objects that are not
    /// kept.
    pub(crate) fn scratch(&self) -> Self {
        Self::numbered_above(self.numbers.highest())
    }

    /// Allocates an object to be filled later, so that objects can refer to each other.
    ///
    /// # Errors
    /// Fails when the document has no object numbers left.
    pub fn reserve<T>(&mut self) -> ObjectWriteResult<ObjectRef<T>> {
        let id = self.allocate()?;
        self.objects.insert(id, None);
        Ok(ObjectRef::from_id(id))
    }

    /// Gives the reserved object `target` its value.
    ///
    /// # Errors
    /// Propagates the failure to encode `value`.
    pub fn fill<T: ToPdfObject>(
        &mut self,
        target: ObjectRef<T>,
        value: &T,
    ) -> ObjectWriteResult<()> {
        self.define(target.id(), value)
    }

    /// Makes `value` the object `id`, which was allocated or reserved before.
    ///
    /// # Errors
    /// Propagates the failure to encode `value`.
    pub(crate) fn define(
        &mut self,
        id: ObjectId,
        value: &impl ToPdfObject,
    ) -> ObjectWriteResult<()> {
        let object = value.to_pdf_object(self)?;
        self.replace(id, object);
        Ok(())
    }

    /// Adds `value` as a new indirect object.
    ///
    /// # Errors
    /// Fails when no object numbers are left or `value` cannot be encoded.
    pub fn add<T: ToPdfObject>(&mut self, value: &T) -> ObjectWriteResult<ObjectRef<T>> {
        // Encoded first: after a failure nothing would fill the object.
        let object = value.to_pdf_object(self)?;
        let id = self.allocate()?;
        self.replace(id, object);
        Ok(ObjectRef::from_id(id))
    }

    /// Adds a stream of `data` that has no entries of its own.
    ///
    /// # Errors
    /// Fails when no object numbers are left.
    pub(crate) fn add_stream(
        &mut self,
        data: impl Into<Bytes>,
    ) -> ObjectWriteResult<ObjectRef<StreamObject>> {
        self.add(&StreamObject::new(0, 0, Dictionary::default(), data))
    }

    /// Replaces an object of the edited document.
    pub fn replace(&mut self, id: ObjectId, mut object: ObjectVariant) {
        object.assign_identity(id);
        self.numbers.include(id.number);
        self.objects.insert(id, Some(PdfObject::new(object)));
    }

    /// Adds an entry to the dictionary `id`, which this store holds.
    ///
    /// # Errors
    /// Fails when it does not, or `id` is not a dictionary.
    pub(crate) fn insert_entry(
        &mut self,
        id: ObjectId,
        key: &[u8],
        value: ObjectVariant,
    ) -> ObjectWriteResult<()> {
        let object = self.objects.get(&id).and_then(Option::as_ref);
        let Some(ObjectVariant::Dictionary(dictionary)) = object.map(PdfObject::value) else {
            return Err(ObjectWriteError::NotADictionary(id));
        };
        let mut dictionary = dictionary.clone();
        dictionary.insert(key, value);
        self.replace(id, ObjectVariant::Dictionary(dictionary));
        Ok(())
    }

    /// Allocates an object number for a value passed to [`Self::replace`] later.
    ///
    /// # Errors
    /// Fails when the document has no object numbers left.
    pub(crate) fn allocate(&mut self) -> ObjectWriteResult<ObjectId> {
        self.numbers.allocate()
    }

    /// The object `number`, if this store holds it.
    pub(crate) fn get(&self, number: u32) -> Option<&ObjectVariant> {
        self.object(number).map(PdfObject::value)
    }

    /// A shared handle of the object `number`, if this store holds it.
    fn object(&self, number: u32) -> Option<&PdfObject> {
        let generations = ObjectId::new(number, 0)..=ObjectId::new(number, u16::MAX);
        let (_, object) = self.objects.range(generations).next_back()?;
        object.as_ref()
    }

    /// The objects that have a value, in object-number order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (ObjectId, &ObjectVariant)> {
        self.shared().map(|(id, object)| (id, object.value()))
    }

    /// Shared handles of the objects that have a value, in object-number order.
    pub(crate) fn shared(&self) -> impl Iterator<Item = (ObjectId, &PdfObject)> {
        self.objects
            .iter()
            .filter_map(|(id, object)| Some((*id, object.as_ref()?)))
    }

    /// The object numbers in use, by this store or the document being edited.
    pub(crate) fn numbers(&self) -> ObjectNumbers {
        self.numbers
    }

    /// The objects to write, in object-number order.
    ///
    /// # Errors
    /// Fails when a reserved object was never filled.
    pub(crate) fn into_objects(self) -> ObjectWriteResult<BTreeMap<ObjectId, ObjectVariant>> {
        self.objects
            .into_iter()
            .map(|(id, object)| {
                let object = object.ok_or(ObjectWriteError::UnfilledObject(id))?;
                Ok((id, object.into_value()))
            })
            .collect()
    }
}

/// Reads the objects of a new document back.
impl ObjectSource for ObjectStore {
    type Error = Infallible;

    fn read_object(&self, id: ObjectId) -> Result<Option<PdfObject>, Self::Error> {
        Ok(self.object(id.number).cloned())
    }
}
