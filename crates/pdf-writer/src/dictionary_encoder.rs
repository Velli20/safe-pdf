//! Construction of dictionaries from typed values.

use bytes::Bytes;
use pdf_object_reader::{
    dictionary::Dictionary, object_variant::ObjectVariant, stream::StreamObject,
};

use crate::{
    object_store::ObjectStore, object_write_error::ObjectWriteResult, to_pdf_object::ToPdfObject,
};

/// Collects the entries of a dictionary, encoding their values.
pub(crate) struct DictionaryEncoder<'a> {
    /// Receives the objects that values refer to.
    objects: &'a mut ObjectStore,
    /// The entries so far.
    dictionary: Dictionary,
}

impl<'a> DictionaryEncoder<'a> {
    /// Creates an encoder of an empty dictionary.
    pub(crate) fn new(objects: &'a mut ObjectStore) -> Self {
        Self::extending(Dictionary::default(), objects)
    }

    /// Creates an encoder that adds to `dictionary` and replaces what it has already.
    pub(crate) fn extending(dictionary: Dictionary, objects: &'a mut ObjectStore) -> Self {
        Self {
            objects,
            dictionary,
        }
    }

    /// Adds a name.
    pub(crate) fn name(&mut self, key: &[u8], name: &[u8]) {
        self.object(key, ObjectVariant::name_from_bytes(name));
    }

    /// Adds a name, if there is one.
    pub(crate) fn optional_name(&mut self, key: &[u8], name: Option<&[u8]>) {
        if let Some(name) = name {
            self.name(key, name);
        }
    }

    /// Adds an object.
    pub(crate) fn object(&mut self, key: &[u8], object: ObjectVariant) {
        self.dictionary.insert(key, object);
    }

    /// Encodes and adds `value`.
    pub(crate) fn entry<T: ToPdfObject + ?Sized>(
        &mut self,
        key: &[u8],
        value: &T,
    ) -> ObjectWriteResult<()> {
        let object = value.to_pdf_object(self.objects)?;
        self.object(key, object);
        Ok(())
    }

    /// Adds `value` as an object of its own and refers to it.
    pub(crate) fn indirect<T: ToPdfObject>(
        &mut self,
        key: &[u8],
        value: &T,
    ) -> ObjectWriteResult<()> {
        let reference = self.objects.add(value)?;
        self.entry(key, &reference)
    }

    /// Encodes and adds `value`, if there is one.
    pub(crate) fn optional(
        &mut self,
        key: &[u8],
        value: Option<impl ToPdfObject>,
    ) -> ObjectWriteResult<()> {
        match value {
            Some(value) => self.entry(key, &value),
            None => Ok(()),
        }
    }

    /// The entries.
    pub(crate) fn into_dictionary(self) -> Dictionary {
        self.dictionary
    }

    /// The dictionary as an object.
    pub(crate) fn finish(self) -> ObjectVariant {
        ObjectVariant::Dictionary(self.dictionary)
    }

    /// A stream of `data` described by the dictionary.
    pub(crate) fn finish_stream(self, data: impl Into<Bytes>) -> ObjectVariant {
        ObjectVariant::Stream(StreamObject::new(0, 0, self.dictionary, data))
    }

    /// A stream of `data` that is already encoded for `filter`.
    pub(crate) fn finish_encoded_stream(mut self, filter: &[u8], data: Bytes) -> ObjectVariant {
        self.name(b"Filter", filter);
        ObjectVariant::Stream(StreamObject::new_encoded(0, 0, self.dictionary, data))
    }
}
