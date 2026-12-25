//! The objects of a file revision, followed by the section that locates them.

use std::io::Write;

use pdf_encryption::{DocumentEncryptor, EntropySource};
use pdf_filter::{encode::CompressionLevel, filter::Filter};
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    stream::StreamObject,
};

use crate::{
    cross_reference_writer::CrossReferenceWriter,
    error::{WriteError, WriteResult},
    object_numbers::ObjectNumbers,
    object_serializer::ObjectSerializer,
    object_stream_writer::ObjectStreamWriter,
    save_options::FileLayout,
};

/// Serializes the objects of one revision and keeps track of where each one is.
pub(crate) struct FileBody<'a> {
    /// The bytes of the revision so far, starting with its header or separator.
    pub(crate) output: Vec<u8>,
    /// The length of the file before this revision.
    pub(crate) preceding_len: usize,
    /// Where the objects are.
    pub(crate) cross_references: CrossReferenceWriter,
    /// Numbers the objects that only the file structure needs.
    pub(crate) numbers: ObjectNumbers,
    /// Encrypts the objects, if the file is encrypted.
    pub(crate) encryptor: Option<DocumentEncryptor>,
    /// Random bytes for encryption.
    pub(crate) entropy: &'a mut dyn EntropySource,
    /// The arrangement of objects.
    pub(crate) layout: FileLayout,
    /// How hard streams are compressed.
    pub(crate) compression: CompressionLevel,
}

impl FileBody<'_> {
    /// Writes `objects`, packing those that can be when the layout is compact.
    pub(crate) fn write_objects(
        &mut self,
        objects: impl IntoIterator<Item = (ObjectId, ObjectVariant)>,
    ) -> WriteResult<()> {
        let mut open_stream: Option<ObjectStreamWriter> = None;
        for (id, object) in objects {
            if self.layout == FileLayout::Classic || !ObjectStreamWriter::accepts(id, &object) {
                self.write_object(id, object)?;
                continue;
            }
            let mut stream = match open_stream.take() {
                Some(stream) => stream,
                None => ObjectStreamWriter::new(self.numbers.allocate()?),
            };
            let index = stream.push(id, &object)?;
            self.cross_references
                .record_compressed(id, stream.id(), index);
            if stream.is_full() {
                self.write_object_stream(stream)?;
            } else {
                open_stream = Some(stream);
            }
        }
        if let Some(stream) = open_stream {
            self.write_object_stream(stream)?;
        }
        Ok(())
    }

    /// Writes an object without encrypting it, as the encryption dictionary must be, and
    /// returns its identity.
    pub(crate) fn write_unencrypted(&mut self, object: &ObjectVariant) -> WriteResult<ObjectId> {
        let id = self.numbers.allocate()?;
        self.serialize(id, object)?;
        Ok(id)
    }

    /// Ends the revision with its cross-reference section and returns its bytes. `/Size` is
    /// added to `trailer`.
    pub(crate) fn finish(mut self, mut trailer: Dictionary) -> WriteResult<Vec<u8>> {
        let byte_offset = self.position()?;
        match self.layout {
            FileLayout::Classic => {
                trailer.insert(b"Size", self.size());
                self.cross_references
                    .write_table(&trailer, &mut self.output)?;
            }
            FileLayout::Compact => {
                let id = self.numbers.allocate()?;
                trailer.insert(b"Size", self.size());
                // The stream lists itself, so it is recorded before it is built.
                self.cross_references.record(id, byte_offset);
                let stream = self.compress(self.cross_references.to_stream(id, trailer)?)?;
                ObjectSerializer::new(&mut self.output)
                    .write_indirect_object(id, &ObjectVariant::Stream(stream))?;
            }
        }
        write!(self.output, "startxref\n{byte_offset}\n%%EOF\n")?;
        Ok(self.output)
    }

    /// The trailer's `/Size`: one more than the highest object number.
    fn size(&self) -> ObjectVariant {
        ObjectVariant::Integer(i64::from(self.numbers.highest()).saturating_add(1))
    }

    /// The position in the file of the next byte written.
    fn position(&self) -> WriteResult<usize> {
        self.preceding_len
            .checked_add(self.output.len())
            .ok_or(WriteError::FileTooLarge)
    }

    /// Writes a completed object stream.
    fn write_object_stream(&mut self, stream: ObjectStreamWriter) -> WriteResult<()> {
        let id = stream.id();
        self.write_object(id, ObjectVariant::Stream(stream.finish()?))
    }

    /// Compresses, encrypts and writes one object on its own.
    fn write_object(&mut self, id: ObjectId, object: ObjectVariant) -> WriteResult<()> {
        let object = match object {
            ObjectVariant::Stream(stream) => ObjectVariant::Stream(self.compress(stream)?),
            object => object,
        };
        let object = match &self.encryptor {
            Some(encryptor) => encryptor.encrypt_object(id, object, self.entropy)?,
            None => object,
        };
        self.serialize(id, &object)
    }

    /// Writes one object as it is and records where.
    fn serialize(&mut self, id: ObjectId, object: &ObjectVariant) -> WriteResult<()> {
        let byte_offset = self.position()?;
        self.cross_references.record(id, byte_offset);
        ObjectSerializer::new(&mut self.output).write_indirect_object(id, object)
    }

    /// Compresses a stream that holds plain data, if that makes it smaller.
    ///
    /// Metadata stays readable to tools that search files for it without parsing them.
    fn compress(&self, mut stream: StreamObject) -> WriteResult<StreamObject> {
        if !stream.filters_applied() {
            return Ok(stream);
        }
        if let Some(ObjectVariant::String(name)) = stream.dictionary.get(b"Type")
            && name.as_bytes() == b"Metadata"
        {
            return Ok(stream);
        }
        let encoded = Filter::FlateDecode.encode(stream.raw_data(), self.compression)?;
        if encoded.len() >= stream.raw_data().len() {
            return Ok(stream);
        }
        stream.dictionary.take(b"DecodeParms");
        stream
            .dictionary
            .insert(b"Filter", ObjectVariant::name_from_bytes(b"FlateDecode"));
        Ok(StreamObject::new_encoded(
            stream.object_number,
            stream.generation_number,
            stream.dictionary,
            encoded,
        ))
    }
}
