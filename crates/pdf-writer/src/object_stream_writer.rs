//! Object streams, which compress many small objects together.

use pdf_filter::encode::CompressionLevel;
use pdf_object_reader::{object_id::ObjectId, object_variant::ObjectVariant, stream::StreamObject};

use crate::error::WriteResult;

/// Packs objects into one object stream.
#[derive(Debug, Default)]
pub struct ObjectStreamWriter {
    /// The numbers of the packed objects, in order.
    members: Vec<ObjectId>,
    /// The serialized objects.
    body: Vec<u8>,
}

impl ObjectStreamWriter {
    /// Whether an object may be stored in an object stream: streams, objects with a
    /// generation above zero and the encryption dictionary may not.
    #[must_use]
    pub fn accepts(id: ObjectId, object: &ObjectVariant) -> bool {
        todo!("apply the restrictions of ISO 32000 §7.5.7")
    }

    /// Appends an object.
    ///
    /// # Errors
    /// Fails when the object cannot be serialized.
    pub fn push(&mut self, id: ObjectId, object: &ObjectVariant) -> WriteResult<()> {
        todo!("serialize the object without obj and endobj")
    }

    /// Builds the stream to store as the object `id`.
    ///
    /// # Errors
    /// Fails when the data cannot be compressed.
    pub fn finish(self, id: ObjectId, level: CompressionLevel) -> WriteResult<StreamObject> {
        todo!("prefix the member offsets and compress")
    }
}
