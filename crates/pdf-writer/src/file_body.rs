//! The objects of a file revision, followed by the section that locates them.

use std::collections::BTreeMap;

use pdf_document::document_origin::DocumentOrigin;
use pdf_encryption::{DocumentEncryptor, EncryptionSettings, EntropySource};
use pdf_filter::{encode::CompressionLevel, filter::Filter};
use pdf_object_reader::{object_id::ObjectId, object_variant::ObjectVariant, stream::StreamObject};
use pdf_object_writer::{ObjectNumbers, ObjectSerializer, ObjectWriteError};
use pdf_xref::xref_writer::XrefWriter;

use crate::{
    error::WriteResult,
    file_output::FileOutput,
    file_writer::{DocumentRoots, Signing},
    object_stream_writer::ObjectStreamWriter,
    revision_trailer::RevisionTrailer,
    save_options::{FileLayout, SaveOptions},
    signature_placeholder::{SignatureObject, SignaturePlaceholder},
};

/// Serializes the objects of one revision and keeps track of where each one is.
pub(crate) struct FileBody<'a> {
    /// The bytes of the revision so far.
    output: FileOutput,
    /// Where the objects are.
    cross_references: XrefWriter,
    /// Numbers the objects that only the file structure needs.
    numbers: ObjectNumbers,
    /// Encrypts the objects, if the file is encrypted.
    encryptor: Option<DocumentEncryptor>,
    /// Random bytes for encryption.
    entropy: &'a mut dyn EntropySource,
    /// The arrangement of objects.
    layout: FileLayout,
    /// How hard streams are compressed.
    compression: CompressionLevel,
}

impl<'a> FileBody<'a> {
    /// Starts a complete file, whose own objects are numbered by `numbers`.
    ///
    /// # Errors
    /// Fails when the encryption cannot be set up.
    pub(crate) fn complete(
        options: &SaveOptions,
        numbers: ObjectNumbers,
        entropy: &'a mut dyn EntropySource,
    ) -> WriteResult<Self> {
        let encryptor = options
            .encryption
            .as_ref()
            .map(|settings| DocumentEncryptor::new(settings, entropy))
            .transpose()?;
        Ok(Self {
            output: FileOutput::with_header(options.version)?,
            cross_references: XrefWriter::for_complete_file(),
            numbers,
            encryptor,
            entropy,
            layout: options.layout,
            compression: options.compression,
        })
    }

    /// Starts an update to the file of `origin`, laid out and encrypted as that file is.
    pub(crate) fn update(
        origin: &DocumentOrigin,
        numbers: ObjectNumbers,
        entropy: &'a mut dyn EntropySource,
    ) -> Self {
        Self {
            output: FileOutput::following(origin.bytes()),
            cross_references: XrefWriter::default(),
            numbers,
            encryptor: origin.decryptor().map(DocumentEncryptor::continuing),
            entropy,
            layout: origin.trailer().into(),
            compression: CompressionLevel::default(),
        }
    }

    /// Writes `objects`, with room for a signature in the object `signing` names. Returns
    /// where in the file the signature goes.
    ///
    /// # Errors
    /// Fails when an object cannot be written.
    pub(crate) fn write_all(
        &mut self,
        mut objects: BTreeMap<ObjectId, ObjectVariant>,
        roots: DocumentRoots,
        signing: Option<Signing<'_>>,
    ) -> WriteResult<Option<SignaturePlaceholder>> {
        let mut placeholder = None;
        if let Some(Signing { object, signer }) = signing
            && let Some(dictionary) = objects.remove(&object)
        {
            let reserved_len = signer.max_signature_len();
            placeholder = Some(self.write_signature(object, dictionary, reserved_len)?);
        }
        self.write_objects(objects, roots.catalog.id())?;
        Ok(placeholder)
    }

    /// Writes `objects`, packing those that can be when the layout is compact.
    ///
    /// The object `catalog` of an encrypted file is not packed, because object streams are
    /// encrypted and some viewers look for the catalog before they have the key.
    fn write_objects(
        &mut self,
        objects: impl IntoIterator<Item = (ObjectId, ObjectVariant)>,
        catalog: ObjectId,
    ) -> WriteResult<()> {
        let mut open_stream: Option<ObjectStreamWriter> = None;
        for (id, object) in objects {
            let stands_alone = self.layout == FileLayout::Classic
                || (self.encryptor.is_some() && id == catalog)
                || !ObjectStreamWriter::accepts(id, &object);
            if stands_alone {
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

    /// Writes the signature dictionary `dictionary` with room for a signature of
    /// `reserved_len` bytes.
    ///
    /// It is never packed, since the signature has to be found in the file as it is. The
    /// signature is not encrypted, unlike the other entries.
    fn write_signature(
        &mut self,
        id: ObjectId,
        dictionary: ObjectVariant,
        reserved_len: usize,
    ) -> WriteResult<SignaturePlaceholder> {
        let object = match &self.encryptor {
            Some(encryptor) => encryptor.encrypt_object(id, dictionary, self.entropy)?,
            None => dictionary,
        };
        let ObjectVariant::Dictionary(dictionary) = &object else {
            return Err(ObjectWriteError::UnfilledObject(id).into());
        };
        let byte_offset = self.output.position()?;
        self.cross_references.record(id, byte_offset);
        self.output.write_signature(&SignatureObject {
            id,
            dictionary,
            reserved_len,
        })
    }

    /// Writes the encryption dictionary, which is not encrypted itself, and returns its
    /// identity; `None` for a file that is not encrypted.
    pub(crate) fn write_encryption(
        &mut self,
        settings: &EncryptionSettings,
    ) -> WriteResult<Option<ObjectId>> {
        let Some(encryptor) = &self.encryptor else {
            return Ok(None);
        };
        let dictionary = encryptor.dictionary(settings, self.entropy)?;
        let id = self.numbers.allocate()?;
        self.serialize(id, &ObjectVariant::Dictionary(dictionary))?;
        Ok(Some(id))
    }

    /// Ends the revision with its cross-reference section and returns its bytes.
    pub(crate) fn finish(mut self, trailer: RevisionTrailer) -> WriteResult<Vec<u8>> {
        let byte_offset = self.output.position()?;
        match self.layout {
            FileLayout::Classic => {
                let highest_number = self.numbers.highest();
                let trailer = trailer.finish(highest_number);
                self.cross_references.fill_gaps(highest_number);
                self.cross_references
                    .write_table(&trailer, self.output.buffer())?;
            }
            FileLayout::Compact => {
                let id = self.numbers.allocate()?;
                let highest_number = self.numbers.highest();
                let trailer = trailer.finish(highest_number);
                self.cross_references.fill_gaps(highest_number);
                let stream = self
                    .cross_references
                    .build_stream(id, byte_offset, trailer)?;
                let stream = self.compress(stream)?;
                ObjectSerializer::new(self.output.buffer())
                    .write_indirect_object(id, &ObjectVariant::Stream(stream))?;
            }
        }
        self.output.finish(byte_offset)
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
        let byte_offset = self.output.position()?;
        self.cross_references.record(id, byte_offset);
        ObjectSerializer::new(self.output.buffer()).write_indirect_object(id, object)?;
        Ok(())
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
