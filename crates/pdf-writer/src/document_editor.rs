//! Changes to existing documents.

use std::io;

use pdf_annotation_core::engine::Snapshot;
use pdf_document::document::PdfDocument;
use pdf_encryption::EntropySource;

use crate::{
    catalog::Catalog,
    content_canvas::ContentCanvas,
    document_assets::DocumentAssets,
    error::WriteResult,
    file_writer::{FileRevision, FileWriter},
    metadata::DocumentMetadata,
    object_ref::ObjectRef,
    object_store::ObjectStore,
    page::{Page, PageSetup},
    save_options::SaveOptions,
    signature::SignatureRequest,
};

/// Changes an existing document.
///
/// Only the objects that change are collected. [`Self::save_incremental`] appends them to
/// the original file; [`Self::save_rewritten`] merges them into a new one.
pub struct DocumentEditor {
    /// The document as it was read.
    document: PdfDocument,
    /// The added and changed objects.
    assets: DocumentAssets,
}

impl DocumentEditor {
    /// Starts editing `document`.
    #[must_use]
    pub fn new(document: PdfDocument) -> Self {
        let objects = ObjectStore::numbered_above(document.origin().highest_object_number());
        Self {
            document,
            assets: DocumentAssets::new(objects),
        }
    }

    /// The document as it was read, without the changes made since.
    #[must_use]
    pub fn document(&self) -> &PdfDocument {
        &self.document
    }

    /// The added and changed objects, and the fonts and structure of added content.
    pub fn assets(&mut self) -> &mut DocumentAssets {
        &mut self.assets
    }

    /// Draws over the page at `index`, in its unrotated coordinates.
    ///
    /// The existing content is isolated first, so graphics state it leaves behind does not
    /// affect what is drawn.
    ///
    /// # Errors
    /// Fails when there is no such page, or `draw` does.
    pub fn draw_over_page(
        &mut self,
        index: usize,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<()> {
        todo!("append content streams to the page and merge its resources under unused names")
    }

    /// Inserts a page before the one at `index`, or at the end when `index` is the page count.
    ///
    /// # Errors
    /// Fails when `index` is past the end, or `draw` does.
    pub fn insert_page(
        &mut self,
        index: usize,
        setup: PageSetup,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<ObjectRef<Page>> {
        todo!("add the page and update its page-tree ancestors")
    }

    /// Removes the page at `index`.
    ///
    /// # Errors
    /// Fails when there is no such page.
    pub fn remove_page(&mut self, index: usize) -> WriteResult<()> {
        todo!("unlink the page and update its page-tree ancestors")
    }

    /// Writes the annotations and field values of an annotation engine's snapshot.
    ///
    /// Annotations whose content was not edited keep their original objects, including
    /// entries the annotation model does not represent.
    ///
    /// # Errors
    /// Fails when an annotation's page does not exist or its appearance cannot be drawn.
    pub fn apply_annotations<State>(&mut self, snapshot: &Snapshot<State>) -> WriteResult<()> {
        todo!("diff the snapshot against the source annotations and replace what changed")
    }

    /// Replaces the document's metadata.
    ///
    /// # Errors
    /// Fails when the document has no object numbers left.
    pub fn set_metadata(&mut self, metadata: &DocumentMetadata) -> WriteResult<()> {
        todo!("replace the metadata stream and the information dictionary")
    }

    /// Writes the original file followed by the changes, which keeps existing signatures
    /// valid. Removed content stays recoverable from the file.
    ///
    /// # Errors
    /// Fails when the original file's cross-reference data was damaged, an object cannot be
    /// written, or `output` fails.
    pub fn save_incremental(
        mut self,
        entropy: &mut dyn EntropySource,
        output: impl io::Write,
    ) -> WriteResult<()> {
        let catalog = self.finish()?;
        FileWriter::new(FileRevision::Update(self.document.origin()), entropy).write(
            self.assets.objects,
            catalog,
            output,
        )
    }

    /// Writes the original file followed by the changes and a signature over all of it.
    ///
    /// # Errors
    /// Fails as [`Self::save_incremental`] does, or when the signer does.
    pub fn save_incremental_signed(
        self,
        request: &SignatureRequest<'_>,
        entropy: &mut dyn EntropySource,
        output: impl io::Write,
    ) -> WriteResult<()> {
        todo!("add the signature field to the document's form and write a signed update")
    }

    /// Writes a new file with the changes merged in and unreachable objects left out.
    ///
    /// Existing signatures become invalid, and the original encryption is replaced by the
    /// one in `options`.
    ///
    /// # Errors
    /// Fails as [`DocumentBuilder::save`](crate::DocumentBuilder::save) does.
    pub fn save_rewritten(
        self,
        options: &SaveOptions,
        entropy: &mut dyn EntropySource,
        output: impl io::Write,
    ) -> WriteResult<()> {
        todo!(
            "copy the objects reachable from the catalog, renumber them and write a complete file"
        )
    }

    /// Writes the added fonts and structure into the object store and returns the catalog,
    /// replaced only when it changed.
    fn finish(&mut self) -> WriteResult<ObjectRef<Catalog>> {
        todo!("fill every reserved object")
    }
}
