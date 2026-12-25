//! Assembly of a PDF file from its objects.

use std::io;

use pdf_document::document_origin::DocumentOrigin;
use pdf_encryption::EntropySource;
use pdf_object_reader::object_id::ObjectId;

use crate::{
    catalog::Catalog,
    error::{WriteError, WriteResult},
    file_body::FileBody,
    information_dictionary::InformationDictionary,
    object_ref::ObjectRef,
    object_store::ObjectStore,
    revision_trailer::RevisionTrailer,
    save_options::SaveOptions,
    signature::SignatureRequest,
};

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
        self,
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
        self,
        options: &SaveOptions,
        objects: ObjectStore,
        roots: DocumentRoots,
    ) -> WriteResult<Vec<u8>> {
        let mut trailer = RevisionTrailer::default();
        trailer.refresh_identifier(self.entropy)?;
        trailer.refer_to(roots);
        let mut body = FileBody::complete(options, objects.numbers(), self.entropy)?;
        body.write_objects(objects.into_objects()?)?;
        if let Some(settings) = &options.encryption
            && let Some(dictionary) = body.write_encryption(settings)?
        {
            trailer.encrypted_by(dictionary);
        }
        body.finish(trailer)
    }

    /// The bytes to append to the file of `origin`; none when no object changed.
    fn assemble_update(
        self,
        origin: &DocumentOrigin,
        objects: ObjectStore,
        roots: DocumentRoots,
    ) -> WriteResult<Vec<u8>> {
        let numbers = objects.numbers();
        let objects = objects.into_objects()?;
        if objects.is_empty() {
            return Ok(Vec::new());
        }
        if origin.decryptor().is_some() {
            return Err(WriteError::EncryptedUpdate);
        }
        let mut trailer = RevisionTrailer::following(origin.trailer())?;
        trailer.refresh_identifier(self.entropy)?;
        trailer.refer_to(roots);
        let mut body = FileBody::update(origin, numbers, self.entropy);
        body.write_objects(objects)?;
        body.finish(trailer)
    }
}
