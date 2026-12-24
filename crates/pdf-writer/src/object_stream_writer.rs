//! Object streams, which compress many small objects together.

use std::io::Write;

use pdf_filter::{encode::CompressionLevel, filter::Filter};
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    stream::StreamObject,
};

use crate::{
    error::{WriteError, WriteResult},
    object_serializer::ObjectSerializer,
};

/// The most objects packed into one stream, so that reading one object does not mean
/// decompressing the whole document.
const MAX_MEMBERS: u32 = 200;

/// Packs objects into one object stream.
#[derive(Debug)]
pub struct ObjectStreamWriter {
    /// The object the stream is stored as.
    id: ObjectId,
    /// The number of packed objects.
    count: u32,
    /// The number and offset of each packed object.
    header: Vec<u8>,
    /// The serialized objects.
    body: Vec<u8>,
}

impl ObjectStreamWriter {
    /// Creates an empty stream to be stored as the object `id`.
    #[must_use]
    pub fn new(id: ObjectId) -> Self {
        Self {
            id,
            count: 0,
            header: Vec::new(),
            body: Vec::new(),
        }
    }

    /// Whether an object may be stored in an object stream: streams and objects with a
    /// generation above zero may not.
    ///
    /// The encryption dictionary may not either, but cannot be told apart here; the caller
    /// has to keep it out.
    #[must_use]
    pub fn accepts(id: ObjectId, object: &ObjectVariant) -> bool {
        id.generation == 0 && !object.is_stream()
    }

    /// The object the stream is stored as.
    #[must_use]
    pub fn id(&self) -> ObjectId {
        self.id
    }

    /// Whether the stream holds as many objects as it should.
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.count >= MAX_MEMBERS
    }

    /// Appends an object and returns its index within the stream.
    ///
    /// # Errors
    /// Fails when the object cannot be serialized.
    pub fn push(&mut self, id: ObjectId, object: &ObjectVariant) -> WriteResult<u32> {
        let index = self.count;
        write!(self.header, "{} {} ", id.number, self.body.len())?;
        ObjectSerializer::new(&mut self.body).write_object(object)?;
        self.body.push(b'\n');
        self.count = index.checked_add(1).ok_or(WriteError::TooManyObjects)?;
        Ok(index)
    }

    /// Builds the stream.
    ///
    /// # Errors
    /// Fails when the data cannot be compressed.
    pub fn finish(self, level: CompressionLevel) -> WriteResult<StreamObject> {
        let first = i64::try_from(self.header.len()).map_err(|_| WriteError::FileTooLarge)?;
        let mut data = self.header;
        data.extend_from_slice(&self.body);
        let dictionary = Dictionary::from_entries([
            (b"Type", ObjectVariant::name_from_bytes(b"ObjStm")),
            (b"N", ObjectVariant::Integer(self.count.into())),
            (b"First", ObjectVariant::Integer(first)),
            (b"Filter", ObjectVariant::name_from_bytes(b"FlateDecode")),
        ]);
        Ok(StreamObject::new_encoded(
            self.id.number,
            self.id.generation,
            dictionary,
            Filter::FlateDecode.encode(&data, level)?,
        ))
    }
}
