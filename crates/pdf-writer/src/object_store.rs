//! The indirect objects of a document being written.

use std::{collections::BTreeMap, convert::Infallible};

use bytes::Bytes;
use pdf_document::document::PdfDocument;
use pdf_object_reader::{
    ObjectSource, dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_object::PdfObject, stream::StreamObject,
};

use crate::{
    edited_objects::EditedObjects,
    error::{WriteError, WriteResult},
    object_numbers::ObjectNumbers,
    object_ref::ObjectRef,
    to_pdf_object::ToPdfObject,
};

/// Allocates object numbers and holds the objects one save writes.
///
/// For a new document that is every object. For an edited one it is the objects added or
/// changed; the rest stay in the source document.
#[derive(Debug, Default)]
pub struct ObjectStore {
    /// The objects to write; `None` marks one reserved but not filled yet.
    objects: BTreeMap<ObjectId, Option<ObjectVariant>>,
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

    /// Allocates an object to be filled later, so that objects can refer to each other.
    ///
    /// # Errors
    /// Fails when the document has no object numbers left.
    pub fn reserve<T>(&mut self) -> WriteResult<ObjectRef<T>> {
        let id = self.allocate()?;
        self.objects.insert(id, None);
        Ok(ObjectRef::from_id(id))
    }

    /// Gives the reserved object `target` its value.
    ///
    /// # Errors
    /// Propagates the failure to encode `value`.
    pub fn fill<T: ToPdfObject>(&mut self, target: ObjectRef<T>, value: &T) -> WriteResult<()> {
        self.define(target.id(), value)
    }

    /// Makes `value` the object `id`, which was allocated or reserved before.
    ///
    /// # Errors
    /// Propagates the failure to encode `value`.
    pub(crate) fn define(&mut self, id: ObjectId, value: &impl ToPdfObject) -> WriteResult<()> {
        let object = value.to_pdf_object(self)?;
        self.replace(id, object);
        Ok(())
    }

    /// Adds `value` as a new indirect object.
    ///
    /// # Errors
    /// Fails when no object numbers are left or `value` cannot be encoded.
    pub fn add<T: ToPdfObject>(&mut self, value: &T) -> WriteResult<ObjectRef<T>> {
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
    ) -> WriteResult<ObjectRef<StreamObject>> {
        self.add(&StreamObject::new(0, 0, Dictionary::default(), data))
    }

    /// Replaces an object of the edited document.
    pub fn replace(&mut self, id: ObjectId, mut object: ObjectVariant) {
        object.assign_identity(id);
        self.numbers.include(id.number);
        self.objects.insert(id, Some(object));
    }

    /// Changes the entries of a dictionary of `document`, or of one added to it.
    ///
    /// # Errors
    /// Fails when `id` is not a dictionary.
    pub(crate) fn edit_dictionary(
        &mut self,
        document: &PdfDocument,
        id: ObjectId,
        edit: impl FnOnce(&mut Dictionary),
    ) -> WriteResult<()> {
        let mut dictionary = EditedObjects::new(document, self)
            .reader()
            .read_indirect(id)?;
        edit(&mut dictionary);
        self.replace(id, ObjectVariant::Dictionary(dictionary));
        Ok(())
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
    ) -> WriteResult<()> {
        match self.objects.get_mut(&id) {
            Some(Some(ObjectVariant::Dictionary(dictionary))) => {
                dictionary.insert(key, value);
                Ok(())
            }
            _ => Err(WriteError::UnknownTaggedObject(id)),
        }
    }

    /// Allocates an object number for a value passed to [`Self::replace`] later.
    ///
    /// # Errors
    /// Fails when the document has no object numbers left.
    pub(crate) fn allocate(&mut self) -> WriteResult<ObjectId> {
        self.numbers.allocate()
    }

    /// The object `number`, if this store holds it.
    pub(crate) fn get(&self, number: u32) -> Option<&ObjectVariant> {
        let generations = ObjectId::new(number, 0)..=ObjectId::new(number, u16::MAX);
        let (_, object) = self.objects.range(generations).next_back()?;
        object.as_ref()
    }

    /// The objects that have a value, in object-number order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (ObjectId, &ObjectVariant)> {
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
    pub(crate) fn into_objects(self) -> WriteResult<BTreeMap<ObjectId, ObjectVariant>> {
        self.objects
            .into_iter()
            .map(|(id, object)| Ok((id, object.ok_or(WriteError::UnfilledObject(id))?)))
            .collect()
    }
}

/// Reads the objects of a new document back.
impl ObjectSource for ObjectStore {
    type Error = Infallible;

    fn read_object(&self, id: ObjectId) -> Result<Option<PdfObject>, Self::Error> {
        Ok(self.get(id.number).cloned().map(PdfObject::new))
    }
}
