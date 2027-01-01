//! Assembly of a PDF file from its objects.

use std::io;

use pdf_document::document_origin::DocumentOrigin;
use pdf_encryption::EntropySource;
use pdf_object_reader::object_id::ObjectId;
use pdf_object_writer::{ObjectRef, ObjectStore, ObjectWriteError};

use crate::{
    catalog::Catalog,
    error::WriteResult,
    file_body::FileBody,
    metadata::DocumentMetadata,
    revision_trailer::RevisionTrailer,
    save_options::SaveOptions,
    signature_placeholder::{PreparedSignature, SignaturePlaceholder},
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
    pub(crate) information: Option<ObjectRef<DocumentMetadata>>,
}

/// The signature to leave room for in a file.
#[derive(Clone, Copy)]
pub(crate) struct Signing {
    /// The object holding the signature dictionary.
    pub(crate) object: ObjectId,
    /// The most bytes the signature may take.
    pub(crate) reserved_len: usize,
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

    /// Writes the file to `output`.
    ///
    /// # Errors
    /// Fails when an object cannot be written, `output` fails, or an updated file has no intact
    /// cross-reference section to follow.
    pub(crate) fn write(
        self,
        objects: ObjectStore,
        roots: DocumentRoots,
        mut output: impl io::Write,
    ) -> WriteResult<()> {
        let original = self.original();
        let revision = self.assemble(objects, roots, None)?;
        output.write_all(original)?;
        output.write_all(&revision.bytes)?;
        output.flush()?;
        Ok(())
    }

    /// Assembles the file in memory, with room for the signature `signing`, which covers all of
    /// the file but itself.
    ///
    /// # Errors
    /// Fails when an object cannot be written, or an updated file has no intact cross-reference
    /// section to follow.
    pub(crate) fn prepare(
        self,
        objects: ObjectStore,
        roots: DocumentRoots,
        signing: Signing,
    ) -> WriteResult<PreparedSignature> {
        let original = self.original();
        let AssembledRevision { bytes, placeholder } =
            self.assemble(objects, roots, Some(signing))?;
        let placeholder = placeholder.ok_or(ObjectWriteError::UnfilledObject(signing.object))?;
        PreparedSignature::new([original, bytes.as_slice()].concat(), placeholder)
    }

    /// The source file that comes before what is written.
    fn original(&self) -> &'a [u8] {
        match self.revision {
            FileRevision::Complete(_) => &[],
            FileRevision::Update(origin) => origin.bytes(),
        }
    }

    /// The bytes this save adds, with room for a signature if there is a `signing`.
    fn assemble(
        self,
        objects: ObjectStore,
        roots: DocumentRoots,
        signing: Option<Signing>,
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
        signing: Option<Signing>,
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
        signing: Option<Signing>,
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
