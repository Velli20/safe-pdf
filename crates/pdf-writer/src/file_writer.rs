//! Assembly of a PDF file from its objects.

use std::io;

use pdf_document::document_origin::DocumentOrigin;
use pdf_encryption::{DocumentEncryptor, EntropySource};
use pdf_object_reader::object_id::ObjectId;

use crate::{
    catalog::Catalog, error::WriteResult, object_ref::ObjectRef, object_store::ObjectStore,
    save_options::SaveOptions, signature::SignatureRequest,
};

/// What a save produces.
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
    /// Fails when an object cannot be written or `output` does.
    pub fn write(
        self,
        objects: ObjectStore,
        catalog: ObjectRef<Catalog>,
        output: impl io::Write,
    ) -> WriteResult<()> {
        todo!("assemble the file and write it")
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
