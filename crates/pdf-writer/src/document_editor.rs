//! Changes to existing documents.

use std::{io, mem, sync::Arc};

use pdf_annotation_core::{engine::Snapshot, models::NewAnnotation, pdf_data::ExplicitDestination};
use pdf_document::{document::PdfDocument, revised_page::RevisedPage};
use pdf_encryption::EntropySource;
use pdf_font_embedding::EmbeddedFont;
use pdf_graphics::{QuarterTurn, rect::Rect};
use pdf_object_reader::object_variant::ObjectVariant;
use pdf_object_writer::{ObjectRef, TextString, ToPdfObject};
use pdf_page_content::PageContent;
use pdf_text_engine::FontSystem;

use crate::{
    annotation_baseline::AnnotationBaseline,
    annotation_editor::AnnotationEditor,
    annotation_object::AnnotationObject,
    content_canvas::ContentCanvas,
    document_assets::DocumentAssets,
    edited_annotations::EditedAnnotations,
    edited_destinations::EditedDestinations,
    edited_document::EditedDocument,
    edited_page_tree::EditedPageTree,
    error::{WriteError, WriteResult},
    file_writer::{DocumentRoots, FileRevision, FileWriter, Signing},
    information_dictionary::InformationDictionary,
    metadata::DocumentMetadata,
    object_copier::{CopiedDocument, ObjectCopier},
    page::{Page, PageSetup},
    page_content_editor::PageContentEditor,
    page_editor::PageEditor,
    save_options::SaveOptions,
    signature::SignatureRequest,
    signature_editor::SignatureEditor,
    xmp_packet::XmpPacket,
};

/// Changes an existing document.
///
/// Only the objects that change are collected. [`Self::save_incremental`] appends them to
/// the original file; [`Self::save_rewritten`] merges them into a new one.
///
/// Pages are given by their index in the document as edited so far, so removing the first page
/// twice removes the first two.
///
/// A clone shares the document and its objects, so it costs little and can keep a state to
/// return to. [`EditHistory`](crate::EditHistory) does so to undo changes.
#[derive(Clone)]
pub struct DocumentEditor {
    /// The document as edited so far, without the changes to its page tree.
    document: EditedDocument,
    /// The current page tree, read once a page is changed.
    page_tree: Option<EditedPageTree>,
    /// The current named destinations, read once one is added.
    destinations: Option<EditedDestinations>,
    /// The information dictionary, if the document has one.
    information: Option<ObjectRef<InformationDictionary>>,
    /// Whether edited annotations have been written.
    has_applied_annotations: bool,
    /// Loads the fonts of existing content.
    font_system: Arc<FontSystem>,
}

impl DocumentEditor {
    /// Starts editing `document`.
    #[must_use]
    pub fn new(document: impl Into<Arc<PdfDocument>>) -> Self {
        let document = document.into();
        let information = match document.origin().trailer().dictionary.get(b"Info") {
            Some(ObjectVariant::Reference(id)) => Some(ObjectRef::from_id(*id)),
            _ => None,
        };
        Self {
            document: EditedDocument::new(document),
            page_tree: None,
            destinations: None,
            information,
            has_applied_annotations: false,
            font_system: FontSystem::bundled(),
        }
    }

    /// Uses `font_system` to read and change existing text, instead of the bundled fonts.
    #[must_use]
    pub fn with_font_system(self, font_system: Arc<FontSystem>) -> Self {
        Self {
            font_system,
            ..self
        }
    }

    /// The document as it was read, without the changes made since.
    #[must_use]
    pub fn document(&self) -> &PdfDocument {
        &self.document.source
    }

    /// Whether the document was encrypted when it was read.
    #[must_use]
    pub fn is_encrypted(&self) -> bool {
        self.document().origin().decryptor().is_some()
    }

    /// The added and changed objects, and the fonts and structure of added content.
    pub fn assets(&mut self) -> &mut DocumentAssets {
        &mut self.document.assets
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

    /// The objects and lines of text that the page at `index` draws, as edited so far.
    ///
    /// # Errors
    /// Fails when there is no such page or its content cannot be read.
    pub fn page_content(&mut self, index: usize) -> WriteResult<PageContent> {
        let fonts = Arc::clone(&self.font_system);
        self.pages()?.content(index, &fonts)
    }

    /// The page at `index` as edited so far, for drawing it without writing the document.
    ///
    /// Later changes do not affect it.
    ///
    /// # Errors
    /// Fails when there is no such page or it cannot be read.
    pub fn revised_page(&mut self, index: usize) -> WriteResult<RevisedPage> {
        self.pages()?.revised_page(index)
    }

    /// Changes the objects that the page at `index` draws, and returns what `edit` does. The
    /// rest of its content stays as it is written, and other pages do not change.
    ///
    /// # Errors
    /// Fails without changing the page when there is no such page, its content cannot be read,
    /// `edit` fails, or no font has the characters of new text.
    pub fn edit_page_content<T>(
        &mut self,
        index: usize,
        edit: impl FnOnce(&mut PageContentEditor<'_>) -> WriteResult<T>,
    ) -> WriteResult<T> {
        let fonts = Arc::clone(&self.font_system);
        self.pages()?.edit_content(index, &fonts, edit)
    }

    /// Replaces `text` by `replacement` wherever it occurs on the page at `index`, and returns
    /// how often it does. It is only found within lines. `fallback` draws what the font of the
    /// text cannot, as [`PageContentEditor::replace_text`] describes.
    ///
    /// # Errors
    /// Fails as [`Self::edit_page_content`] and [`PageContentEditor::replace_text`] do.
    pub fn replace_text(
        &mut self,
        index: usize,
        text: &str,
        replacement: &str,
        fallback: Option<ObjectRef<EmbeddedFont>>,
    ) -> WriteResult<usize> {
        self.edit_page_content(index, |page| {
            let found = page.content().find(text);
            for span in &found {
                page.replace_text(span, replacement, fallback)?;
            }
            Ok(found.len())
        })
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

    /// Moves the page at `from` so that its index becomes `to`.
    ///
    /// Links, bookmarks, form fields and tags stay with the page. Page labels belong to
    /// positions, so the page gets the one of its new position. The reading order of a tagged
    /// document stays as it was.
    ///
    /// # Errors
    /// Fails without changing anything when there is no page at either index, or the page cannot
    /// be read.
    pub fn move_page(&mut self, from: usize, to: usize) -> WriteResult<()> {
        self.pages()?.relocate(from, to)
    }

    /// Turns the page at `index` clockwise by `turn` from how it is displayed now. Its
    /// coordinates stay the same.
    ///
    /// # Errors
    /// Fails without changing anything when there is no such page or it cannot be read.
    pub fn rotate_page(&mut self, index: usize, turn: QuarterTurn) -> WriteResult<()> {
        self.pages()?.rotate(index, turn)
    }

    /// Shows only the part of the page at `index` within `bounds`, in its unrotated coordinates.
    /// Bounds that contain the whole medium undo earlier cropping.
    ///
    /// The rest is hidden, not removed, and can be recovered from the document.
    ///
    /// # Errors
    /// Fails without changing anything when there is no such page, it cannot be read, or nothing
    /// of its medium is within `bounds`.
    pub fn crop_page(&mut self, index: usize, bounds: Rect) -> WriteResult<()> {
        self.pages()?.crop(index, bounds)
    }

    /// Adds `links` to `page`, and returns their objects in the same order.
    ///
    /// # Errors
    /// Fails when a link is invalid or no object numbers are left.
    pub(crate) fn add_links(
        &mut self,
        page: ObjectRef<Page>,
        links: &[NewAnnotation],
    ) -> WriteResult<Vec<ObjectRef<AnnotationObject>>> {
        self.pages()?.add_links(page, links)
    }

    /// Gives a place in the document a name that links can use.
    ///
    /// # Errors
    /// Fails when another place has the name, since links to it would lead elsewhere. Also
    /// fails when the catalog cannot be read or the document has no object numbers left.
    pub fn name_destination(
        &mut self,
        name: &str,
        destination: ExplicitDestination,
    ) -> WriteResult<()> {
        let destinations = match &mut self.destinations {
            Some(destinations) => destinations,
            unread => unread.insert(EditedDestinations::read(&self.document)?),
        };
        destinations.add(name, destination, &mut self.document.assets.objects)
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
        let baseline = AnnotationBaseline::read(&self.document.source)?;
        let edits = EditedAnnotations::new(&baseline, snapshot.data())?;
        self.has_applied_annotations = true;
        let PageEditor { document, tree } = self.pages()?;
        AnnotationEditor::new(document, tree, font, &edits)?.apply()
    }

    /// Replaces the document's metadata. Without a language in `metadata`, the document keeps
    /// the one it declares.
    ///
    /// The new metadata claims no conformance to standards, since the changes may break them.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read or the document has no object numbers left.
    pub fn set_metadata(&mut self, metadata: &DocumentMetadata) -> WriteResult<()> {
        let objects = &mut self.document.assets.objects;
        let packet = objects.add(&XmpPacket::new(metadata, &[]))?;
        let language = metadata.language.as_deref().map(TextString);
        let language = language
            .map(|language| language.to_pdf_object(objects))
            .transpose()?;
        self.document.edit_catalog(|catalog| {
            catalog.insert(b"Metadata", ObjectVariant::Reference(packet.id()));
            if let Some(language) = language {
                catalog.insert(b"Lang", language);
            }
        })?;

        let Some(target) = self.information else {
            return Ok(());
        };
        // An unreadable dictionary has nothing to keep.
        let mut information: InformationDictionary = self
            .document
            .reader()
            .read_indirect(target.id())
            .unwrap_or_default();
        let objects = &mut self.document.assets.objects;
        information.describe(metadata, objects)?;
        objects.fill(target, &information)?;
        Ok(())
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
        self.write_update(roots, None, entropy, output)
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
        let signing = Signing {
            object: signature,
            signer: request.signer,
        };
        let roots = self.finish()?;
        self.write_update(roots, Some(signing), entropy, output)
    }

    /// Writes the original file followed by the changes, which are complete.
    fn write_update(
        self,
        roots: DocumentRoots,
        signing: Option<Signing<'_>>,
        entropy: &mut dyn EntropySource,
        output: impl io::Write,
    ) -> WriteResult<()> {
        let EditedDocument { source, assets, .. } = self.document;
        FileWriter::new(FileRevision::Update(source.origin()), entropy).write(
            assets.objects,
            roots,
            signing,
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
        self.document.edit_catalog(|catalog| {
            // The header states the version, and the permissions belong to signatures.
            catalog.take(b"Version");
            catalog.take(b"Perms");
        })?;

        let roots = self.finish()?;
        let copier = ObjectCopier::new(self.document.objects());
        let CopiedDocument { objects, roots } = copier.copy(roots)?;
        FileWriter::new(FileRevision::Complete(options), entropy)
            .write(objects, roots, None, output)
    }

    /// The pages, with their tree read on first use.
    fn pages(&mut self) -> WriteResult<PageEditor<'_>> {
        let tree = match &mut self.page_tree {
            Some(tree) => tree,
            unread => unread.insert(EditedPageTree::load(&mut self.document)?),
        };
        Ok(PageEditor {
            document: &mut self.document,
            tree,
        })
    }

    /// Writes the changed page tree and named destinations, the added fonts and the structure
    /// into the object store, and returns what the trailer refers to.
    fn finish(&mut self) -> WriteResult<DocumentRoots> {
        let DocumentAssets {
            objects,
            fonts,
            structure,
        } = &mut self.document.assets;
        if let Some(tree) = &self.page_tree {
            tree.write(objects)?;
        }
        fonts.finish(objects)?;
        let added = mem::take(structure);
        if let Some(destinations) = &self.destinations {
            destinations.write(&mut self.document)?;
        }
        if !added.is_empty() {
            self.document.add_structure(&added)?;
        }
        Ok(DocumentRoots {
            catalog: ObjectRef::from_id(self.document.catalog_object()?),
            information: self.information,
        })
    }
}
