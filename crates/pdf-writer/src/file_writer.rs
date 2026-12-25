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
    information_dictionary::InformationDictionary,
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
    /// Signatures over earlier revisions stay valid. The update uses the source file's kind of
    /// cross-reference section. Encrypted files cannot be updated yet.
    Update(&'a DocumentOrigin),
}

/// The objects a trailer refers to.
#[derive(Clone, Copy)]
pub struct DocumentRoots {
    /// The catalog.
    pub catalog: ObjectRef<Catalog>,
    /// The information dictionary, if the document has one. New documents describe
    /// themselves in their metadata stream only.
    pub information: Option<ObjectRef<InformationDictionary>>,
}

impl DocumentRoots {
    /// Adds the references to `trailer`.
    fn insert_into(self, trailer: &mut Dictionary) {
        trailer.insert(b"Root", ObjectVariant::Reference(self.catalog.id()));
        if let Some(information) = self.information {
            trailer.insert(b"Info", ObjectVariant::Reference(information.id()));
        }
    }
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
        roots: DocumentRoots,
        mut output: impl io::Write,
    ) -> WriteResult<()> {
        match self.revision {
            FileRevision::Complete(options) => {
                let file = self.assemble_complete(options, objects, roots)?;
                output.write_all(&file)?;
            }
            FileRevision::Update(origin) => {
                let update = self.assemble_update(origin, objects, roots)?;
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
    #[expect(unused_variables, reason = "not implemented yet")]
    pub fn write_signed(
        self,
        objects: ObjectStore,
        roots: DocumentRoots,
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
        roots: DocumentRoots,
    ) -> WriteResult<Vec<u8>> {
        let mut trailer = Dictionary::default();
        self.refresh_identifier(&mut trailer)?;
        let encryptor = options
            .encryption
            .as_ref()
            .map(|settings| DocumentEncryptor::new(settings, self.entropy))
            .transpose()?;
        let mut body = FileBody {
            output: options.version.header().to_vec(),
            preceding_len: 0,
            cross_references: CrossReferenceWriter::for_complete_file(),
            numbers: objects.numbers(),
            encryptor,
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
        roots.insert_into(&mut trailer);
        body.finish(trailer)
    }

    /// The bytes to append to the file of `origin`; none when no object changed.
    fn assemble_update(
        &mut self,
        origin: &DocumentOrigin,
        objects: ObjectStore,
        roots: DocumentRoots,
    ) -> WriteResult<Vec<u8>> {
        let mut numbers = objects.numbers();
        numbers.include(origin.highest_object_number());
        let objects = objects.into_objects()?;
        if objects.is_empty() {
            return Ok(Vec::new());
        }
        if origin.decryptor().is_some() {
            return Err(WriteError::EncryptedUpdate);
        }
        let previous = origin
            .trailer()
            .offset
            .ok_or(WriteError::NoCrossReferenceSection)?;

        let mut trailer = origin.trailer().dictionary.as_ref().clone();
        let layout = match trailer.take(b"Type") {
            Some(ObjectVariant::String(name)) if name.as_bytes() == b"XRef" => FileLayout::Compact,
            _ => FileLayout::Classic,
        };
        for key in SECTION_KEYS {
            trailer.take(key);
        }
        self.refresh_identifier(&mut trailer)?;
        trailer.insert(b"Prev", ObjectVariant::Integer(previous.try_into()?));
        roots.insert_into(&mut trailer);

        let ends_line = matches!(origin.bytes().last(), Some(b'\n' | b'\r'));
        let mut body = FileBody {
            output: if ends_line { Vec::new() } else { vec![b'\n'] },
            preceding_len: origin.bytes().len(),
            cross_references: CrossReferenceWriter::default(),
            numbers,
            encryptor: None,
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
}
