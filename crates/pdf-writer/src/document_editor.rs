//! Changes to existing documents.

use std::io;

use pdf_annotation_core::engine::Snapshot;
use pdf_document::document::PdfDocument;
use pdf_encryption::EntropySource;
use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    annotation_baseline::AnnotationBaseline,
    annotation_editor::AnnotationEditor,
    content_canvas::ContentCanvas,
    document_assets::DocumentAssets,
    edited_catalog::EditedCatalog,
    edited_objects::EditedObjects,
    edited_page_tree::EditedPageTree,
    edited_structure::EditedStructure,
    error::{WriteError, WriteResult},
    file_writer::{DocumentRoots, FileRevision, FileWriter},
    font::EmbeddedFont,
    information_dictionary::InformationDictionary,
    metadata::DocumentMetadata,
    object_copier::{CopiedDocument, ObjectCopier},
    object_ref::ObjectRef,
    object_store::ObjectStore,
    page::{Page, PageSetup},
    page_editor::PageEditor,
    save_options::SaveOptions,
    signature::SignatureRequest,
    signature_editor::SignatureEditor,
    to_pdf_object::{TextString, ToPdfObject},
    xmp_packet::XmpPacket,
};

/// Changes an existing document.
///
/// Only the objects that change are collected. [`Self::save_incremental`] appends them to
/// the original file; [`Self::save_rewritten`] merges them into a new one.
///
/// Pages are given by their index in the document as edited so far, so removing the first page
/// twice removes the first two.
pub struct DocumentEditor {
    /// The document as it was read.
    document: PdfDocument,
    /// The added and changed objects.
    assets: DocumentAssets,
    /// The current page tree, read once a page is changed.
    page_tree: Option<EditedPageTree>,
    /// The information dictionary, if the document has one.
    information: Option<ObjectRef<InformationDictionary>>,
    /// Whether edited annotations have been written.
    has_applied_annotations: bool,
}

impl DocumentEditor {
    /// Starts editing `document`.
    #[must_use]
    pub fn new(document: PdfDocument) -> Self {
        let objects = ObjectStore::numbered_above(document.origin().highest_object_number());
        let information = match document.origin().trailer().dictionary.get(b"Info") {
            Some(ObjectVariant::Reference(id)) => Some(ObjectRef::from_id(*id)),
            _ => None,
        };
        Self {
            document,
            assets: DocumentAssets::new(objects),
            page_tree: None,
            information,
            has_applied_annotations: false,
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
        self.pages()?.draw_over(index, draw)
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
        self.pages()?.insert(index, setup, draw)
    }

    /// Removes the page at `index`. Links and bookmarks to it lead nowhere afterwards.
    ///
    /// # Errors
    /// Fails when there is no such page.
    pub fn remove_page(&mut self, index: usize) -> WriteResult<()> {
        self.pages()?.remove(index)
    }

    /// Writes the annotations and field values of `snapshot`, the edited state of the
    /// annotations read from this document. Its pages are those the document was read with.
    ///
    /// What was not edited keeps its original objects. What was keeps the entries the
    /// annotation model does not represent, and its appearance as long as that still fits.
    /// `font` draws the text of new appearances. The value of a password field is left out.
    ///
    /// # Errors
    /// Fails before changing anything when `snapshot` is of another document or annotations
    /// were applied before. Fails halfway, after which the editor should be dropped, when an
    /// annotation cannot be written, a new field has the name of another one, or text has to
    /// be drawn and there is no `font`.
    pub fn apply_annotations<State>(
        &mut self,
        snapshot: &Snapshot<State>,
        font: Option<ObjectRef<EmbeddedFont>>,
    ) -> WriteResult<()> {
        if self.has_applied_annotations {
            return Err(WriteError::AnnotationsAlreadyApplied);
        }
        let baseline = AnnotationBaseline::read(&self.document)?;
        baseline.check_origin(snapshot.data())?;
        self.has_applied_annotations = true;
        let PageEditor {
            document,
            assets,
            tree,
        } = self.pages()?;
        AnnotationEditor::new(document, assets, tree, font, &baseline, snapshot.data())?.apply()
    }

    /// Replaces the document's metadata. Without a language in `metadata`, the document keeps
    /// the one it declares.
    ///
    /// The new metadata claims no conformance to standards, since the changes may break them.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read or the document has no object numbers left.
    pub fn set_metadata(&mut self, metadata: &DocumentMetadata) -> WriteResult<()> {
        let objects = &mut self.assets.objects;
        let mut catalog = EditedCatalog::read(&self.document, objects)?;
        let packet = objects.add(&XmpPacket::new(metadata, &[]))?;
        catalog
            .dictionary
            .insert(b"Metadata", ObjectVariant::Reference(packet.id()));
        if let Some(language) = &metadata.language {
            let language = TextString(language).to_pdf_object(objects)?;
            catalog.dictionary.insert(b"Lang", language);
        }
        catalog.write(objects);

        let Some(target) = self.information else {
            return Ok(());
        };
        // An unreadable dictionary has nothing to keep.
        let mut information: InformationDictionary = EditedObjects::new(&self.document, objects)
            .reader()
            .read_indirect(target.id())
            .unwrap_or_default();
        information.describe(metadata, objects)?;
        objects.fill(target, &information)
    }

    /// Writes the original file followed by the changes, which keeps existing signatures
    /// valid. Removed content stays recoverable from the file. An encrypted file stays
    /// encrypted, with the same passwords and permissions.
    ///
    /// # Errors
    /// Fails when the cross-reference data of the original file was damaged, an object cannot
    /// be written, or `output` fails.
    pub fn save_incremental(
        mut self,
        entropy: &mut dyn EntropySource,
        output: impl io::Write,
    ) -> WriteResult<()> {
        let roots = self.finish()?;
        FileWriter::new(FileRevision::Update(self.document.origin()), entropy).write(
            self.assets.objects,
            roots,
            output,
        )
    }

    /// Writes the original file followed by the changes and a signature over all of it.
    ///
    /// # Errors
    /// Fails as [`Self::save_incremental`] does, or when the signer does. Also fails when the
    /// field to sign holds a signature or is of another type, when a certifying signature
    /// would not be the first, or when a new field is needed and the document has no pages.
    pub fn save_incremental_signed(
        mut self,
        request: &SignatureRequest<'_>,
        entropy: &mut dyn EntropySource,
        output: impl io::Write,
    ) -> WriteResult<()> {
        let signature = SignatureEditor::new(self.pages()?)?.add(request)?;
        let roots = self.finish()?;
        FileWriter::new(FileRevision::Update(self.document.origin()), entropy).write_signed(
            self.assets.objects,
            roots,
            signature,
            request.signer,
            output,
        )
    }

    /// Writes a new file with the changes merged in and unreachable objects left out.
    ///
    /// Existing signatures become invalid, and the original encryption is replaced by the
    /// one in `options`.
    ///
    /// # Errors
    /// Fails as [`DocumentBuilder::save`](crate::DocumentBuilder::save) does, and when `options`
    /// name a standard: what the document had before cannot be checked against it.
    pub fn save_rewritten(
        mut self,
        options: &SaveOptions,
        entropy: &mut dyn EntropySource,
        output: impl io::Write,
    ) -> WriteResult<()> {
        if !options.conformance.is_empty() {
            return Err(WriteError::UnverifiableConformance);
        }
        let objects = &mut self.assets.objects;
        let mut catalog = EditedCatalog::read(&self.document, objects)?;
        // The header states the version, and the permissions belong to signatures.
        catalog.dictionary.take(b"Version");
        catalog.dictionary.take(b"Perms");
        catalog.write(objects);

        let roots = self.finish()?;
        let source = EditedObjects::new(&self.document, &self.assets.objects);
        let CopiedDocument { objects, roots } = ObjectCopier::new(source).copy(roots)?;
        FileWriter::new(FileRevision::Complete(options), entropy).write(objects, roots, output)
    }

    /// The pages, with their tree read on first use.
    fn pages(&mut self) -> WriteResult<PageEditor<'_>> {
        let tree = match &mut self.page_tree {
            Some(tree) => tree,
            unread => unread.insert(EditedPageTree::load(
                &self.document,
                &mut self.assets.objects,
            )?),
        };
        Ok(PageEditor {
            document: &self.document,
            assets: &mut self.assets,
            tree,
        })
    }

    /// Writes the changed page tree, the added fonts and the structure into the object store,
    /// and returns what the trailer refers to.
    fn finish(&mut self) -> WriteResult<DocumentRoots> {
        let objects = &mut self.assets.objects;
        if let Some(tree) = &self.page_tree {
            tree.write(objects)?;
        }
        self.assets.fonts.finish(objects)?;
        if !self.assets.structure.is_empty() {
            EditedStructure::new(&self.document, &self.assets.structure, objects).write()?;
        }
        Ok(DocumentRoots {
            catalog: ObjectRef::from_id(EditedCatalog::locate(&self.document)?),
            information: self.information,
        })
    }
}
