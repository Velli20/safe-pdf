//! Assembly of a PDF file from its objects.

use std::{collections::BTreeMap, io};

use pdf_document::document_origin::DocumentOrigin;
use pdf_encryption::EntropySource;
use pdf_object_reader::{object_id::ObjectId, object_variant::ObjectVariant};

use crate::{
    catalog::Catalog,
    error::{WriteError, WriteResult},
    file_body::FileBody,
    information_dictionary::InformationDictionary,
    object_ref::ObjectRef,
    object_store::ObjectStore,
    revision_trailer::RevisionTrailer,
    save_options::SaveOptions,
    signature::Signer,
    signature_placeholder::SignaturePlaceholder,
};

/// What a save produces.
#[derive(Clone, Copy)]
pub enum FileRevision<'a> {
    /// A complete file.
    Complete(&'a SaveOptions),
    /// The source file unchanged, followed by the new and changed objects.
    ///
    /// Signatures over earlier revisions stay valid. The update uses the source file's kind of
    /// cross-reference section, and its encryption.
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

/// The signature dictionary among the objects of a file.
#[derive(Clone, Copy)]
struct ReservedSignature {
    /// The object holding it.
    object: ObjectId,
    /// Bytes to reserve for the signature.
    len: usize,
}

/// The bytes of a revision.
#[derive(Default)]
struct AssembledRevision {
    /// The bytes.
    bytes: Vec<u8>,
    /// Where in the whole file the signature goes, if there is to be one.
    placeholder: Option<SignaturePlaceholder>,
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
        let revision = self.revision;
        let update = self.assemble(objects, roots, None)?.bytes;
        if let FileRevision::Update(origin) = revision {
            output.write_all(origin.bytes())?;
        }
        output.write_all(&update)?;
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
        roots: DocumentRoots,
        signature: ObjectId,
        signer: &dyn Signer,
        mut output: impl io::Write,
    ) -> WriteResult<()> {
        let reserved = ReservedSignature {
            object: signature,
            len: signer.max_signature_len(),
        };
        let revision = self.revision;
        let AssembledRevision { bytes, placeholder } =
            self.assemble(objects, roots, Some(reserved))?;
        let placeholder = placeholder.ok_or(WriteError::UnfilledObject(signature))?;
        let mut file = match revision {
            FileRevision::Complete(_) => bytes,
            FileRevision::Update(origin) => [origin.bytes(), bytes.as_slice()].concat(),
        };
        placeholder.fill(&mut file, signer)?;
        output.write_all(&file)?;
        output.flush()?;
        Ok(())
    }

    /// The bytes this save adds, with room for `signature` if there is one.
    fn assemble(
        self,
        objects: ObjectStore,
        roots: DocumentRoots,
        signature: Option<ReservedSignature>,
    ) -> WriteResult<AssembledRevision> {
        match self.revision {
            FileRevision::Complete(options) => {
                self.assemble_complete(options, objects, roots, signature)
            }
            FileRevision::Update(origin) => self.assemble_update(origin, objects, roots, signature),
        }
    }

    /// Assembles a complete file.
    fn assemble_complete(
        self,
        options: &SaveOptions,
        objects: ObjectStore,
        roots: DocumentRoots,
        signature: Option<ReservedSignature>,
    ) -> WriteResult<AssembledRevision> {
        let mut trailer = RevisionTrailer::default();
        trailer.refresh_identifier(self.entropy)?;
        trailer.refer_to(roots);
        let mut body = FileBody::complete(options, objects.numbers(), self.entropy)?;
        let placeholder = body.write_all(objects.into_objects()?, roots, signature)?;
        if let Some(settings) = &options.encryption
            && let Some(dictionary) = body.write_encryption(settings)?
        {
            trailer.encrypted_by(dictionary);
        }
        Ok(AssembledRevision {
            bytes: body.finish(trailer)?,
            placeholder,
        })
    }

    /// Assembles what to append to the file of `origin`; nothing when no object changed.
    fn assemble_update(
        self,
        origin: &DocumentOrigin,
        objects: ObjectStore,
        roots: DocumentRoots,
        signature: Option<ReservedSignature>,
    ) -> WriteResult<AssembledRevision> {
        let numbers = objects.numbers();
        let objects = objects.into_objects()?;
        if objects.is_empty() {
            return Ok(AssembledRevision::default());
        }
        let mut trailer = RevisionTrailer::following(origin.trailer())?;
        trailer.refresh_identifier(self.entropy)?;
        trailer.refer_to(roots);
        let mut body = FileBody::update(origin, numbers, self.entropy);
        let placeholder = body.write_all(objects, roots, signature)?;
        Ok(AssembledRevision {
            bytes: body.finish(trailer)?,
            placeholder,
        })
    }
}

impl FileBody<'_> {
    /// Writes `objects`, with room for `signature` in the object holding it.
    fn write_all(
        &mut self,
        mut objects: BTreeMap<ObjectId, ObjectVariant>,
        roots: DocumentRoots,
        signature: Option<ReservedSignature>,
    ) -> WriteResult<Option<SignaturePlaceholder>> {
        let mut placeholder = None;
        if let Some(ReservedSignature { object, len }) = signature
            && let Some(dictionary) = objects.remove(&object)
        {
            placeholder = Some(self.write_signature(object, dictionary, len)?);
        }
        self.write_objects(objects, roots.catalog.id())?;
        Ok(placeholder)
    }
}
