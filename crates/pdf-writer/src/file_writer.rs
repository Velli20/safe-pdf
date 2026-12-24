//! Assembly of a PDF file from its objects.

use std::io;

use pdf_document::document_origin::DocumentOrigin;
use pdf_encryption::{DocumentEncryptor, EncryptionError, EntropySource};
use pdf_filter::encode::CompressionLevel;
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_string::PdfString, string_kind::StringKind,
};

use crate::{
    catalog::Catalog,
    cross_reference_writer::CrossReferenceWriter,
    error::{WriteError, WriteResult},
    file_body::FileBody,
    object_ref::ObjectRef,
    object_store::ObjectStore,
    save_options::{FileLayout, SaveOptions},
    signature::SignatureRequest,
};

/// Trailer entries that describe one cross-reference section rather than the document.
const SECTION_KEYS: [&[u8]; 6] = [
    b"W",
    b"Index",
    b"Length",
    b"Filter",
    b"DecodeParms",
    b"XRefStm",
];

/// What a save produces.
#[derive(Clone, Copy)]
pub enum FileRevision<'a> {
    /// A complete file.
    Complete(&'a SaveOptions),
    /// The source file unchanged, followed by the new and changed objects.
    ///
    /// Signatures over earlier revisions stay valid. The update is encrypted with the
    /// source file's own key and methods, and uses its kind of cross-reference section.
    Update(&'a DocumentOrigin),
}

/// Assembles files: header, body, cross-references and trailer.
pub struct FileWriter<'a> {
    /// The kind of file to write.
    revision: FileRevision<'a>,
    /// Random bytes for the file identifier and for encryption.
    entropy: &'a mut dyn EntropySource,
}

impl<'a> FileWriter<'a> {
    /// Creates a writer of `revision`.
    pub fn new(revision: FileRevision<'a>, entropy: &'a mut dyn EntropySource) -> Self {
        Self { revision, entropy }
    }

    /// Writes the file to `output`.
    ///
    /// # Errors
    /// Fails when an object cannot be written or `output` does, or when an updated file has no
    /// intact cross-reference section to follow.
    pub fn write(
        mut self,
        objects: ObjectStore,
        catalog: ObjectRef<Catalog>,
        mut output: impl io::Write,
    ) -> WriteResult<()> {
        match self.revision {
            FileRevision::Complete(options) => {
                let file = self.assemble_complete(options, objects, catalog)?;
                output.write_all(&file)?;
            }
            FileRevision::Update(origin) => {
                let update = self.assemble_update(origin, objects, catalog)?;
                output.write_all(origin.bytes())?;
                output.write_all(&update)?;
            }
        }
        output.flush()?;
        Ok(())
    }

    /// Writes the file with the signature held by the object `signature`.
    ///
    /// The file is assembled in memory first, because the signature covers all of it but
    /// the signature itself.
    ///
    /// # Errors
    /// Fails as [`Self::write`] does, or when the signer does.
    pub fn write_signed(
        self,
        objects: ObjectStore,
        catalog: ObjectRef<Catalog>,
        signature: ObjectId,
        request: &SignatureRequest<'_>,
        output: impl io::Write,
    ) -> WriteResult<()> {
        todo!("assemble with a placeholder, sign the byte ranges and fill the placeholder")
    }

    /// The bytes of a complete file.
    fn assemble_complete(
        &mut self,
        options: &SaveOptions,
        objects: ObjectStore,
        catalog: ObjectRef<Catalog>,
    ) -> WriteResult<Vec<u8>> {
        let mut trailer = Dictionary::default();
        self.refresh_identifier(&mut trailer)?;
        let mut body = FileBody {
            output: options.version.header().to_vec(),
            preceding_len: 0,
            cross_references: CrossReferenceWriter::for_complete_file(),
            structure: ObjectStore::numbered_above(objects.highest_number()),
            encryptor: self.encryptor()?,
            entropy: &mut *self.entropy,
            layout: options.layout,
            compression: options.compression,
        };
        body.write_objects(objects.into_objects()?)?;
        if let Some(settings) = &options.encryption
            && let Some(encryptor) = &body.encryptor
        {
            let dictionary = encryptor.dictionary(settings, body.entropy)?;
            let id = body.write_unencrypted(&ObjectVariant::Dictionary(dictionary))?;
            trailer.insert(b"Encrypt", ObjectVariant::Reference(id));
        }
        trailer.insert(b"Root", ObjectVariant::Reference(catalog.id()));
        body.finish(trailer)
    }

    /// The bytes to append to the file of `origin`; none when no object changed.
    fn assemble_update(
        &mut self,
        origin: &DocumentOrigin,
        objects: ObjectStore,
        catalog: ObjectRef<Catalog>,
    ) -> WriteResult<Vec<u8>> {
        let highest_number = objects.highest_number().max(origin.highest_object_number());
        let objects = objects.into_objects()?;
        if objects.is_empty() {
            return Ok(Vec::new());
        }
        let previous = origin
            .trailer()
            .offset
            .ok_or(WriteError::NoCrossReferenceSection)?;
        let previous = i64::try_from(previous).map_err(|_| WriteError::FileTooLarge)?;

        let mut trailer = origin.trailer().dictionary.as_ref().clone();
        let layout = match trailer.take(b"Type") {
            Some(ObjectVariant::String(name)) if name.as_bytes() == b"XRef" => FileLayout::Compact,
            _ => FileLayout::Classic,
        };
        for key in SECTION_KEYS {
            trailer.take(key);
        }
        self.refresh_identifier(&mut trailer)?;
        trailer.insert(b"Prev", ObjectVariant::Integer(previous));
        trailer.insert(b"Root", ObjectVariant::Reference(catalog.id()));

        let ends_line = matches!(origin.bytes().last(), Some(b'\n' | b'\r'));
        let mut body = FileBody {
            output: if ends_line { Vec::new() } else { vec![b'\n'] },
            preceding_len: origin.bytes().len(),
            cross_references: CrossReferenceWriter::default(),
            structure: ObjectStore::numbered_above(highest_number),
            encryptor: self.encryptor()?,
            entropy: &mut *self.entropy,
            layout,
            compression: CompressionLevel::default(),
        };
        body.write_objects(objects)?;
        body.finish(trailer)
    }

    /// Gives `trailer` the `/ID` of a new revision: the first string identifies the document
    /// and stays, the second identifies the revision.
    ///
    /// An encrypted file without an identifier is left without one, because its key may have
    /// been derived from the absence. So is one with an identifier of another form.
    fn refresh_identifier(&mut self, trailer: &mut Dictionary) -> WriteResult<()> {
        let permanent = match trailer.get(b"ID") {
            Some(ObjectVariant::Array(strings)) => strings.first().cloned(),
            Some(_) => return Ok(()),
            None if trailer.get(b"Encrypt").is_some() => return Ok(()),
            None => None,
        };
        let mut bytes = [0; 16];
        self.entropy
            .fill(&mut bytes)
            .map_err(EncryptionError::Entropy)?;
        let revision = PdfString::from(bytes, StringKind::Hexadecimal);
        let permanent = permanent.unwrap_or_else(|| revision.clone());
        trailer.insert(
            b"ID",
            ObjectVariant::Array(vec![permanent, revision].into()),
        );
        Ok(())
    }

    /// The encryptor of the revision, or `None` when it is not encrypted.
    fn encryptor(&mut self) -> WriteResult<Option<DocumentEncryptor>> {
        match &self.revision {
            FileRevision::Complete(options) => options
                .encryption
                .as_ref()
                .map(|settings| DocumentEncryptor::new(settings, self.entropy))
                .transpose()
                .map_err(Into::into),
            FileRevision::Update(origin) => {
                Ok(origin.decryptor().map(DocumentEncryptor::continuing))
            }
        }
    }
}
