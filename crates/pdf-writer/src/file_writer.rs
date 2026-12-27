//! Assembly of a PDF file from its objects.

use std::io;

use pdf_document::document_origin::DocumentOrigin;
use pdf_encryption::EntropySource;
use pdf_object_reader::object_id::ObjectId;

use crate::{
    catalog::Catalog, error::WriteResult, file_body::FileBody,
    information_dictionary::InformationDictionary, object_ref::ObjectRef,
    object_store::ObjectStore, object_write_error::ObjectWriteError,
    revision_trailer::RevisionTrailer, save_options::SaveOptions, signature::Signer,
    signature_placeholder::SignaturePlaceholder,
};

/// What a save produces.
#[derive(Clone, Copy)]
pub(crate) enum FileRevision<'a> {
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
pub(crate) struct DocumentRoots {
    /// The catalog.
    pub(crate) catalog: ObjectRef<Catalog>,
    /// The information dictionary, if the document has one. New documents describe
    /// themselves in their metadata stream only.
    pub(crate) information: Option<ObjectRef<InformationDictionary>>,
}

/// The signature to write into a file.
#[derive(Clone, Copy)]
pub(crate) struct Signing<'a> {
    /// The object holding the signature dictionary.
    pub(crate) object: ObjectId,
    /// Signs the file.
    pub(crate) signer: &'a dyn Signer,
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
pub(crate) struct FileWriter<'a> {
    /// The kind of file to write.
    revision: FileRevision<'a>,
    /// Random bytes for the file identifier and for encryption.
    entropy: &'a mut dyn EntropySource,
}

impl<'a> FileWriter<'a> {
    /// Creates a writer of `revision`.
    pub(crate) fn new(revision: FileRevision<'a>, entropy: &'a mut dyn EntropySource) -> Self {
        Self { revision, entropy }
    }

    /// Writes the file to `output`, signed if there is a `signing`.
    ///
    /// A signature covers all of the file but itself, so a signed file is assembled in memory
    /// first.
    ///
    /// # Errors
    /// Fails when an object cannot be written, the signer or `output` fails, or an updated
    /// file has no intact cross-reference section to follow.
    pub(crate) fn write(
        self,
        objects: ObjectStore,
        roots: DocumentRoots,
        signing: Option<Signing<'_>>,
        mut output: impl io::Write,
    ) -> WriteResult<()> {
        let original: Option<&[u8]> = match self.revision {
            FileRevision::Complete(_) => None,
            FileRevision::Update(origin) => Some(origin.bytes()),
        };
        let AssembledRevision { bytes, placeholder } = self.assemble(objects, roots, signing)?;
        let Some(Signing { object, signer }) = signing else {
            output.write_all(original.unwrap_or_default())?;
            output.write_all(&bytes)?;
            output.flush()?;
            return Ok(());
        };
        let placeholder = placeholder.ok_or(ObjectWriteError::UnfilledObject(object))?;
        let mut file = match original {
            Some(original) => [original, bytes.as_slice()].concat(),
            None => bytes,
        };
        placeholder.fill(&mut file, signer)?;
        output.write_all(&file)?;
        output.flush()?;
        Ok(())
    }

    /// The bytes this save adds, with room for a signature if there is a `signing`.
    fn assemble(
        self,
        objects: ObjectStore,
        roots: DocumentRoots,
        signing: Option<Signing<'_>>,
    ) -> WriteResult<AssembledRevision> {
        match self.revision {
            FileRevision::Complete(options) => {
                self.assemble_complete(options, objects, roots, signing)
            }
            FileRevision::Update(origin) => self.assemble_update(origin, objects, roots, signing),
        }
    }

    /// Assembles a complete file.
    fn assemble_complete(
        self,
        options: &SaveOptions,
        objects: ObjectStore,
        roots: DocumentRoots,
        signing: Option<Signing<'_>>,
    ) -> WriteResult<AssembledRevision> {
        let mut trailer = RevisionTrailer::default();
        trailer.refresh_identifier(self.entropy)?;
        trailer.refer_to(roots);
        let mut body = FileBody::complete(options, objects.numbers(), self.entropy)?;
        let placeholder = body.write_all(objects.into_objects()?, roots, signing)?;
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
        signing: Option<Signing<'_>>,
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
        let placeholder = body.write_all(objects, roots, signing)?;
        Ok(AssembledRevision {
            bytes: body.finish(trailer)?,
            placeholder,
        })
    }
}
