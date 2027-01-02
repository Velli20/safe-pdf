//! Changes to existing documents.

use std::{
    collections::{BTreeMap, BTreeSet},
    io, mem,
    sync::Arc,
};

use bytes::Bytes;
use pdf_annotation_core::{
    engine::Snapshot,
    models::{AnnotationId, DocumentData, NewAnnotation},
    pdf_data::{AnnotationDestination, ExplicitDestination},
};
use pdf_document::{
    document::PdfDocument, document_destinations::ResolvedDestination,
    document_outline::DocumentOutline, revised_page::RevisedPage,
};
use pdf_document_edit::{
    edited_destinations::EditedDestinations, edited_objects::EditedPlaces,
    edited_page_tree::EditedPageTree, page_copy_report::PageCopyReport,
};
use pdf_encryption::EntropySource;
use pdf_font_embedding::EmbeddedFont;
use pdf_graphics::{QuarterTurn, rect::Rect, transform::Transform};
use pdf_object_reader::object_variant::ObjectVariant;
use pdf_object_writer::{ObjectRef, TextString, ToPdfObject};
use pdf_optional_content::OptionalContentProperties;
use pdf_page_content::{PageContent, PageObjectId, PageReading, PageText, TextQuery};
use pdf_signature::{DocumentState, PendingChanges, SignatureImpact};
use pdf_standards::{AccessibilityFinding, Conformance};
use pdf_structure::DocumentStructure;
use pdf_text_engine::FontSystem;

use crate::{
    accessibility_check::AccessibilityCheck,
    annotation_baseline::AnnotationBaseline,
    annotation_editor::{AnnotationEditor, AppliedAnnotations},
    annotation_object::AnnotationObject,
    content_canvas::ContentCanvas,
    copied_document::CopiedDocument,
    copied_objects::CopiedObjects,
    document_assets::DocumentAssets,
    edited_annotations::EditedAnnotations,
    edited_document::EditedDocument,
    error::{WriteError, WriteResult},
    file_writer::{DocumentRoots, FileRevision, FileWriter, Signing},
    form_uses::FormUses,
    metadata::DocumentMetadata,
    new_text_font::NewTextFont,
    page::{Page, PageSetup},
    page_content_editor::PageContentEditor,
    page_editor::{PageEditor, PageLayer},
    paragraph_style::CharacterStyle,
    recognized_text::RecognizedText,
    recognized_text_layer::RecognizedTextLayer,
    redaction::Redaction,
    redaction_check::RedactionCheck,
    redaction_report::{RedactionProblem, RedactionReport},
    redactor::Redactor,
    replacement_report::ReplacementReport,
    save_options::SaveOptions,
    signature::{SignatureRequest, Signer},
    signature_editor::SignatureEditor,
    signature_placeholder::PreparedSignature,
    structure_editor::StructureEditor,
    tab_order::TabOrder,
    xmp_document::{DUBLIN_CORE, PDF_UA},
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
    /// The object holding the information dictionary, if there is one.
    information: Option<ObjectRef<DocumentMetadata>>,
    /// The metadata stream that replaces the document's own, once its metadata is replaced.
    metadata_stream: Option<ObjectRef<XmpPacket>>,
    /// Whether edited annotations have been written.
    has_applied_annotations: bool,
    /// The orders in which pages are to list their annotations, by the numbers of the pages.
    annotation_orders: BTreeMap<usize, Vec<AnnotationId>>,
    /// Loads the fonts of existing content.
    font_system: Arc<FontSystem>,
}

impl DocumentEditor {
    /// Starts editing `document`.
    #[must_use]
    pub fn new(document: impl Into<Arc<PdfDocument>>) -> Self {
        let document = document.into();
        let trailer = &document.origin().trailer().dictionary;
        let information = trailer.reference(b"Info").map(ObjectRef::from_id);
        Self {
            document: EditedDocument::new(document),
            page_tree: None,
            destinations: None,
            information,
            metadata_stream: None,
            has_applied_annotations: false,
            annotation_orders: BTreeMap::new(),
            font_system: FontSystem::bundled(),
        }
    }

    /// The fonts that existing text is read and changed with. More can be added to them.
    #[must_use]
    pub fn font_system(&self) -> &Arc<FontSystem> {
        &self.font_system
    }

    /// Uses `font_system` to read and change existing text, instead of the bundled fonts.
    #[must_use]
    pub fn with_font_system(self, font_system: Arc<FontSystem>) -> Self {
        Self {
            font_system,
            ..self
        }
    }

    /// The fonts that `edit` would show new text in, in the order it shows the text. This editor
    /// does not change: `edit` is made to a clone of it.
    ///
    /// A font is listed for each part of the text, also when it is the one that the text should
    /// look like. Spaces alone are left out, and text of annotations and fields is not listed.
    ///
    /// # Errors
    /// Fails when `edit` does.
    pub fn preview_fonts<T, E>(
        &self,
        edit: impl FnOnce(&mut Self) -> Result<T, E>,
    ) -> Result<Vec<NewTextFont>, E> {
        let mut preview = self.clone();
        preview.document.assets.font_log = Some(Vec::new());
        edit(&mut preview)?;
        Ok(preview.document.assets.font_log.unwrap_or_default())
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
        self.pages()?.draw_layer(index, PageLayer::Above, draw)
    }

    /// The numbers of the pages in their current order.
    ///
    /// The number of a page is the index it had when the document was read. Pages added since
    /// have the numbers after those, in the order they were added. Pages keep their numbers when
    /// others are moved or removed.
    ///
    /// Annotations and [`Self::apply_annotations`] identify pages by these numbers.
    ///
    /// # Errors
    /// Fails when the page tree cannot be read or no object numbers are left.
    pub fn page_numbers(&mut self) -> WriteResult<Vec<usize>> {
        Ok(self.pages()?.tree.page_numbers())
    }

    /// The optional content that the document declares now, including that of imported pages.
    /// `None` when there is none or its declaration cannot be read.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read.
    pub fn optional_content(&self) -> WriteResult<Option<OptionalContentProperties>> {
        let catalog = self.document.catalog()?;
        Ok(self.document.reader().lenient(&catalog, b"OCProperties"))
    }

    /// The bookmarks as edited so far, with the current indices of the pages they lead to. What
    /// is damaged is left out.
    ///
    /// # Errors
    /// Fails when the catalog or page tree cannot be read or no object numbers are left.
    pub fn outline(&mut self) -> WriteResult<DocumentOutline> {
        let catalog = self.document.catalog()?;
        Ok(DocumentOutline::read(&catalog, &self.places()?))
    }

    /// The place that `destination`, as a link or action states it, stands for in the document as
    /// edited so far. `None` when there is no such place, or not any more.
    ///
    /// # Errors
    /// Fails as [`Self::outline`] does.
    pub fn resolve_destination(
        &mut self,
        destination: &AnnotationDestination,
    ) -> WriteResult<Option<ResolvedDestination>> {
        Ok(self.places()?.resolve(destination))
    }

    /// The places that links and bookmarks can lead to now.
    fn places(&mut self) -> WriteResult<EditedPlaces<'_>> {
        let pages = self.pages()?.tree.pages();
        let mut places = self.document.objects().destinations(pages)?;
        // Those that were added are not in the catalog yet.
        let named = self.destinations.iter().flat_map(EditedDestinations::iter);
        places.add_named(named.map(|(name, place)| (name.clone(), place.clone())));
        Ok(places)
    }

    /// The objects and lines of text that the page at `index` draws, as edited so far.
    ///
    /// # Errors
    /// Fails when there is no such page or its content cannot be read.
    pub fn page_content(&mut self, index: usize) -> WriteResult<PageContent> {
        let fonts = Arc::clone(&self.font_system);
        self.pages()?.content(index, &[], &fonts)
    }

    /// The objects and lines of text that a form XObject draws, as edited so far, with their
    /// positions on the page.
    ///
    /// `form` leads to it from the page at `index`: it starts with the identity of a form on the
    /// page, followed by that of a form in it, and so on. When it is empty, this is
    /// [`Self::page_content`].
    ///
    /// # Errors
    /// Fails when there is no such page or form, or its content cannot be read.
    pub fn form_content(
        &mut self,
        index: usize,
        form: &[PageObjectId],
    ) -> WriteResult<PageContent> {
        let fonts = Arc::clone(&self.font_system);
        self.pages()?.content(index, form, &fonts)
    }

    /// The text of the page at `index` as edited so far, including that in form XObjects, for
    /// searching it. A page without a usable page box has none.
    ///
    /// # Errors
    /// Fails when there is no such page or its content cannot be read.
    pub fn page_text(&mut self, index: usize) -> WriteResult<PageText> {
        let revised = self.revised_page(index)?;
        let content = revised.content_stream()?;
        let fonts = &self.font_system;
        Ok(PageText::read(revised.page(), content.as_ref(), fonts))
    }

    /// The logical structure of the document as edited so far, which says what its content is and
    /// in which order it is read. What is damaged is left out.
    ///
    /// # Errors
    /// Fails when the catalog or page tree cannot be read or no object numbers are left.
    pub fn structure(&mut self) -> WriteResult<DocumentStructure> {
        let pages = self.pages()?.tree.pages();
        let catalog = self.document.catalog()?;
        let reader = self.document.reader();
        Ok(DocumentStructure::read(&catalog, &pages, &reader))
    }

    /// Changes the logical structure of the document, and returns what `edit` does: tags content and
    /// annotations, and changes what the elements are and say, and their order.
    ///
    /// What was tagged while drawing since the document was read is part of the structure then. The
    /// identities of its elements in [`Self::assets`] are not valid afterwards.
    ///
    /// # Errors
    /// Fails without changing the document when the structure or a page cannot be read, `edit`
    /// fails, or an element is invalid.
    pub fn edit_structure<T>(
        &mut self,
        edit: impl FnOnce(&mut StructureEditor<'_>) -> WriteResult<T>,
    ) -> WriteResult<T> {
        let before = self.clone();
        let result = self.change_structure(edit);
        if result.is_err() {
            *self = before;
        }
        result
    }

    /// Does what [`Self::edit_structure`] does, but can fail halfway.
    fn change_structure<T>(
        &mut self,
        edit: impl FnOnce(&mut StructureEditor<'_>) -> WriteResult<T>,
    ) -> WriteResult<T> {
        let added = mem::take(&mut self.document.assets.structure);
        if !added.is_empty() {
            self.document.add_structure(&added)?;
        }
        let structure = self.structure()?;
        let fonts = Arc::clone(&self.font_system);
        let mut editor = StructureEditor::new(self.pages()?, structure, &fonts);
        let result = edit(&mut editor)?;
        editor.finish()?;
        Ok(result)
    }

    /// What the page at `index` says as edited so far, in the order it is read by `structure`,
    /// which [`Self::structure`] returned after the last change.
    ///
    /// # Errors
    /// Fails when there is no such page or its content cannot be read.
    pub fn page_reading(
        &mut self,
        index: usize,
        structure: &DocumentStructure,
    ) -> WriteResult<PageReading> {
        let revised = self.revised_page(index)?;
        let content = revised.content_stream()?;
        let (page, fonts) = (revised.page(), &self.font_system);
        Ok(PageReading::read(page, content.as_ref(), structure, fonts))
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
        self.pages()?
            .edit_content(index, &[], FormUses::This, &fonts, edit)
    }

    /// Changes the objects that a form XObject draws, and returns what `edit` does. `form` leads
    /// to it from the page at `index`, as in [`Self::form_content`].
    ///
    /// Positions are on the page, where `form` leads to. With [`FormUses::All`], every other place
    /// that draws the form changes too, also on other pages. The forms around it and the rest of
    /// the page stay the same either way.
    ///
    /// The form still only shows what is within its bounds. What is added to it cannot be tagged.
    ///
    /// # Errors
    /// Fails without changing the document when there is no such page or form, its content cannot
    /// be read, `edit` fails, or no font has the characters of new text. Also fails with
    /// [`FormUses::This`] when the form or one around it is tagged, and with [`FormUses::All`]
    /// when the form has no resources of its own.
    pub fn edit_form_content<T>(
        &mut self,
        index: usize,
        form: &[PageObjectId],
        uses: FormUses,
        edit: impl FnOnce(&mut PageContentEditor<'_>) -> WriteResult<T>,
    ) -> WriteResult<T> {
        let fonts = Arc::clone(&self.font_system);
        self.pages()?.edit_content(index, form, uses, &fonts, edit)
    }

    /// The indices of the pages that a change to all uses of a form XObject can affect, including
    /// the one at `index`. `form` leads to it from there, as in [`Self::form_content`]; when it is
    /// empty, only that page is affected.
    ///
    /// These are the pages whose resources lead to the form, also through other forms, patterns,
    /// fonts and soft masks. Some of them may not draw it. Annotations that do are not considered.
    ///
    /// # Errors
    /// Fails when there is no such page or form, or a page cannot be read.
    pub fn pages_with_form(
        &mut self,
        index: usize,
        form: &[PageObjectId],
    ) -> WriteResult<BTreeSet<usize>> {
        let fonts = Arc::clone(&self.font_system);
        self.pages()?.pages_with_form(index, form, &fonts)
    }

    /// Copies the objects `ids` that the page at `index` draws, as edited so far, for
    /// [`Self::paste_objects`]. With `form`, they are those of the form XObject it leads to, as in
    /// [`Self::form_content`].
    ///
    /// Objects of a form are copied as the form draws them, not cut off at its bounds and without
    /// what applies to the form as a whole, such as its opacity.
    ///
    /// # Errors
    /// Fails when there is no such page, form or object, its content cannot be read, an object is
    /// clipped by text, or its color is set outside of the form.
    pub fn copy_objects(
        &mut self,
        index: usize,
        form: &[PageObjectId],
        ids: &[PageObjectId],
    ) -> WriteResult<CopiedObjects> {
        let fonts = Arc::clone(&self.font_system);
        self.pages()?.copy_objects(index, form, ids, &fonts)
    }

    /// Draws `copied` above everything on the page at `index`, or in the form that `form` leads to,
    /// as in [`Self::edit_form_content`]. The objects can be from any page of any document.
    ///
    /// They are where they were on their page, mapped through `matrix`, which works in page space.
    /// Patterns do not move along. The objects are on the same layers and are not tagged. Within a
    /// document they share fonts and images with the originals; another document gets copies of
    /// those and of the layers with every call.
    ///
    /// The new objects can be changed like others. They are a single form XObject when they
    /// depend on resources that cannot be given to this page, such as color spaces that stand for
    /// those of devices.
    ///
    /// # Errors
    /// Fails without changing the document when there is no such page or form, something cannot be
    /// read, or `matrix` cannot be inverted. Also fails as [`Self::edit_form_content`] does.
    pub fn paste_objects(
        &mut self,
        index: usize,
        form: &[PageObjectId],
        uses: FormUses,
        copied: &CopiedObjects,
        matrix: &Transform,
    ) -> WriteResult<()> {
        let fonts = Arc::clone(&self.font_system);
        let mut edited = self.clone();
        edited
            .pages()?
            .paste_objects(index, form, uses, copied, matrix, &fonts)?;
        *self = edited;
        Ok(())
    }

    /// Replaces what `query` finds on the page at `index` by `replacement`, and returns how often
    /// it does. Text is only found within lines. `fallback` draws what the font of the
    /// text cannot, as [`PageContentEditor::replace_text`] describes.
    ///
    /// # Errors
    /// Fails as [`Self::edit_page_content`] and [`PageContentEditor::replace_text`] do.
    pub fn replace_text(
        &mut self,
        index: usize,
        query: &TextQuery,
        replacement: &str,
        fallback: Option<ObjectRef<EmbeddedFont>>,
    ) -> WriteResult<usize> {
        self.edit_page_content(index, |page| {
            let found = page.content().find(query);
            for span in &found {
                page.replace_text(span, replacement, fallback)?;
            }
            Ok(found.len())
        })
    }

    /// Replaces what `query` finds in the paragraphs of the page at `index` by `replacement`, and
    /// breaks the lines of those paragraphs again. Text is also found where it continues on the
    /// next line. What cannot be replaced stays as it is and is returned with the reason.
    ///
    /// To replace only some of the matches, or those in a form XObject, pass those that
    /// [`PageContent::find_in_paragraphs`] finds to
    /// [`PageContentEditor::replace_text_reflowed`].
    ///
    /// # Errors
    /// Fails as [`Self::edit_page_content`] does.
    pub fn replace_text_reflowed(
        &mut self,
        index: usize,
        query: &TextQuery,
        replacement: &str,
        fallback: Option<ObjectRef<EmbeddedFont>>,
    ) -> WriteResult<ReplacementReport> {
        self.edit_page_content(index, |page| {
            let found = page.content().find_in_paragraphs(query).into_iter();
            let spans: Vec<_> = found.map(|found| found.span).collect();
            Ok(page.replace_text_reflowed(&spans, replacement, fallback))
        })
    }

    /// Changes the look of what `query` finds in the paragraphs of the page at `index`, and breaks
    /// the lines of those paragraphs again where it takes more or less space. Text is also found
    /// where it continues on the next line. What cannot be changed stays as it is and is returned
    /// with the reason.
    ///
    /// # Errors
    /// Fails as [`Self::edit_page_content`] does.
    pub fn restyle_text_reflowed(
        &mut self,
        index: usize,
        query: &TextQuery,
        style: &CharacterStyle,
        fallback: Option<ObjectRef<EmbeddedFont>>,
    ) -> WriteResult<ReplacementReport> {
        self.edit_page_content(index, |page| {
            let found = page.content().find_in_paragraphs(query).into_iter();
            let spans: Vec<_> = found.map(|found| found.span).collect();
            Ok(page.restyle_text_reflowed(&spans, style, fallback))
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

    /// Removes the pages at all indices but `pages`, for a document of only those.
    ///
    /// Annotations, form fields, bookmarks, named destinations and tags that belong only to
    /// removed pages are removed too. Bookmarks that hold others which stay are kept.
    ///
    /// This is not redaction, which [`Self::save_redacted`] does. Metadata, attachments, scripts and
    /// resources shared by pages stay, as do elements that were added to the structure with this
    /// editor. Only [`Self::save_rewritten`] writes a file without what was removed.
    ///
    /// # Errors
    /// Fails without changing anything when `pages` is empty, there is no page at one of the
    /// indices, something cannot be read or no object numbers are left.
    pub fn retain_pages(&mut self, pages: &BTreeSet<usize>) -> WriteResult<()> {
        let mut edited = self.clone();
        let mut named = edited.destinations.take();
        edited.pages()?.retain(pages, &mut named)?;
        edited.destinations = named;
        *self = edited;
        Ok(())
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

    /// Inserts a copy of the page at `index` after it, and returns what is not the same on it.
    ///
    /// The copy shares its fonts and images with the original, but either can be changed without
    /// the other. Its form fields are fields of their own with the same values. It is not tagged.
    /// Annotations and values that [`Self::apply_annotations`] has not written yet are not on
    /// it.
    ///
    /// # Errors
    /// Fails without changing anything when there is no such page, it cannot be read or no
    /// object numbers are left.
    pub fn duplicate_page(&mut self, index: usize) -> WriteResult<PageCopyReport> {
        self.copy_pages(|pages| pages.duplicate(index))
    }

    /// Inserts copies of the pages of `source` at the indices `pages`, in that order, before the
    /// page at `index`, or at the end when `index` is the page count. Returns what is not the
    /// same on them.
    ///
    /// Annotations, links between the pages, form fields, layers and the bookmarks that lead to
    /// the pages are copied too. The bookmarks follow those the document has. Tags, page labels,
    /// attachments and the order in which fields are calculated are not copied, and scripts still
    /// use the names that renamed fields had.
    ///
    /// # Errors
    /// Fails without changing anything when `index` is past the end, `source` has no such page
    /// or it is listed twice, something cannot be read or no object numbers are left.
    pub fn import_pages(
        &mut self,
        index: usize,
        source: impl Into<Arc<PdfDocument>>,
        pages: &[usize],
    ) -> WriteResult<PageCopyReport> {
        self.copy_pages(|editor| editor.import(index, source.into(), pages))
    }

    /// Lets `copy` add pages to a clone, which replaces this once it succeeds.
    fn copy_pages(
        &mut self,
        copy: impl FnOnce(PageEditor<'_>) -> WriteResult<PageCopyReport>,
    ) -> WriteResult<PageCopyReport> {
        let mut edited = self.clone();
        let report = copy(edited.pages()?)?;
        *self = edited;
        Ok(report)
    }

    /// Turns the page at `index` clockwise by `turn` from how it is displayed now. Its
    /// coordinates stay the same.
    ///
    /// # Errors
    /// Fails without changing anything when there is no such page or it cannot be read.
    pub fn rotate_page(&mut self, index: usize, turn: QuarterTurn) -> WriteResult<()> {
        self.pages()?.rotate(index, turn)
    }

    /// Turns what the page at `index` draws by `skew`, the clockwise angle in degrees by which its
    /// lines are turned as displayed, back around the middle of the page.
    ///
    /// The page keeps its size, so its corners can be cut off, and others are empty. What is cut off
    /// is hidden, not removed. Images are drawn turned and keep their pixels. Annotations and
    /// patterns stay where they are.
    ///
    /// # Errors
    /// Fails without changing anything when the angle is not less than 45 degrees to either side,
    /// there is no such page, or it cannot be read.
    pub fn straighten_page(&mut self, index: usize, skew: f32) -> WriteResult<()> {
        self.pages()?.straighten(index, skew)
    }

    /// Adds `text`, which was recognized on an image of the page at `index`, as invisible text above
    /// its content, and returns the number of words. The page looks the same. Words without text or
    /// an area are left out.
    ///
    /// The image shows the page as it is displayed now, with its rotation and crop box, at any
    /// size. Text that was added before stays.
    ///
    /// # Errors
    /// Fails without changing the page when there is no such page, its content cannot be read, the
    /// size of the image is not positive, a position is not finite, or the document has more than
    /// 65535 distinct characters of recognized text.
    pub fn add_recognized_text(
        &mut self,
        index: usize,
        text: &RecognizedText,
    ) -> WriteResult<usize> {
        let displayed = self.revised_page(index)?.page().page_bounds(None);
        let displayed = displayed.ok_or(WriteError::InvalidPlacement)?;
        let layer = RecognizedTextLayer::new(text, &displayed)?;
        let count = layer.word_count();
        if count > 0 {
            self.draw_over_page(index, |canvas| canvas.draw_recognized_text(&layer))?;
        }
        Ok(count)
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
            unread => unread.insert(EditedDestinations::read(self.document.objects())?),
        };
        Ok(destinations.add(name, destination, &mut self.document.assets.objects)?)
    }

    /// Writes the annotations and field values of `snapshot`, the edited state of the
    /// annotations read from this document. It gives pages by their [`Self::page_numbers`], and
    /// has to have adopted the pages added to the document that it has annotations on.
    ///
    /// What was not edited keeps its original objects. What was keeps the entries the
    /// annotation model does not represent, and its appearance as long as that still fits.
    /// `font` draws the text of new appearances. The value of a password field is left out.
    ///
    /// Renamed fields keep their names in actions that submit, reset or hide them up to date.
    /// Scripts are not changed; the result lists the old names they use.
    ///
    /// # Errors
    /// Fails without changing anything when `snapshot` is of another document, annotations
    /// were applied before, an annotation cannot be written, a new or renamed field has the
    /// name of another one, a field would lose a limit that the group it is in states, or text
    /// has to be drawn and there is no `font`.
    pub fn apply_annotations<State>(
        &mut self,
        snapshot: &Snapshot<State>,
        font: Option<ObjectRef<EmbeddedFont>>,
    ) -> WriteResult<AppliedAnnotations> {
        if self.has_applied_annotations {
            return Err(WriteError::AnnotationsAlreadyApplied);
        }
        let baseline = AnnotationBaseline::read(&self.document.source, snapshot.adopted_pages())?;
        let mut edited = self.clone();
        let applied = edited.write_annotations(&baseline, snapshot.data(), font)?;
        *self = edited;
        Ok(applied)
    }

    /// Writes the difference between `baseline` and `data`.
    fn write_annotations(
        &mut self,
        baseline: &AnnotationBaseline,
        data: &DocumentData,
        font: Option<ObjectRef<EmbeddedFont>>,
    ) -> WriteResult<AppliedAnnotations> {
        let edits = EditedAnnotations::new(baseline, data)?;
        self.has_applied_annotations = true;
        let orders = mem::take(&mut self.annotation_orders);
        let PageEditor { document, tree } = self.pages()?;
        AnnotationEditor::new(document, tree, font, &edits)?.apply(&orders)
    }

    /// Makes the page with the number `page`, one of [`Self::page_numbers`], list its
    /// annotations in the order `order`, which the tab key follows with
    /// [`TabOrder::Annotations`] and [`TabOrder::Widgets`], and in which they are drawn.
    /// Annotations that are not in `order` keep their places in the list, and those that are
    /// not on the page are passed over.
    ///
    /// [`Self::apply_annotations`] or saving puts them in order. Those created since the
    /// document was read, or on added pages, are only known to the former.
    ///
    /// # Errors
    /// Fails when annotations were applied already or there is no such page.
    pub fn set_annotation_order(
        &mut self,
        page: usize,
        order: Vec<AnnotationId>,
    ) -> WriteResult<()> {
        if self.has_applied_annotations {
            return Err(WriteError::AnnotationsAlreadyApplied);
        }
        if !self.page_numbers()?.contains(&page) {
            return Err(WriteError::PageOutOfRange(page));
        }
        self.annotation_orders.insert(page, order);
        Ok(())
    }

    /// Whether [`Self::set_annotation_order`] was given an order that was not applied yet.
    #[must_use]
    pub fn has_annotation_orders(&self) -> bool {
        !self.annotation_orders.is_empty()
    }

    /// The order in which the page with the number `page` lists the annotations of `snapshot`,
    /// with those that [`Self::set_annotation_order`] was given in that order. New ones are
    /// last.
    ///
    /// # Errors
    /// Fails when the annotations the document was read with cannot be.
    pub fn annotation_order<State>(
        &self,
        page: usize,
        snapshot: &Snapshot<State>,
    ) -> WriteResult<Vec<AnnotationId>> {
        let baseline = AnnotationBaseline::read(&self.document.source, snapshot.adopted_pages())?;
        let annotations = snapshot.data().annotations.iter();
        let mut listed: Vec<_> = annotations
            .filter(|annotation| AnnotationBaseline::page_index(annotation) == page)
            .map(|annotation| annotation.id)
            .collect();
        listed.sort_by_key(|id| baseline.position(*id).unwrap_or(usize::MAX));
        let mut seen = BTreeSet::new();
        let order = self.annotation_orders.get(&page).into_iter().flatten();
        let order: Vec<_> = order
            .filter(|id| listed.contains(id) && seen.insert(**id))
            .copied()
            .collect();
        let places = listed.iter_mut().filter(|id| order.contains(id));
        for (place, id) in places.zip(&order) {
            *place = *id;
        }
        Ok(listed)
    }

    /// The order in which the tab key goes through the annotations of the page at `index`.
    /// `None` when the page leaves it to the viewer.
    ///
    /// # Errors
    /// Fails when there is no such page or it cannot be read.
    pub fn page_tab_order(&mut self, index: usize) -> WriteResult<Option<TabOrder>> {
        self.pages()?.tab_order(index)
    }

    /// Sets the order in which the tab key goes through the annotations of the page at
    /// `index`, or leaves it to the viewer.
    ///
    /// # Errors
    /// Fails when there is no such page or it cannot be read.
    pub fn set_page_tab_order(&mut self, index: usize, order: Option<TabOrder>) -> WriteResult<()> {
        self.pages()?.set_tab_order(index, order)
    }

    /// What the document says about itself in its information dictionary, as edited so far, and
    /// the language it declares. Damaged entries are left out.
    ///
    /// `None` when there is no readable information dictionary. Metadata streams are not read,
    /// so this includes documents that only have one of those, such as the ones
    /// [`DocumentBuilder`](crate::DocumentBuilder) creates.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read.
    pub fn metadata(&self) -> WriteResult<Option<DocumentMetadata>> {
        let reader = self.document.reader();
        let metadata: Option<DocumentMetadata> = match self.information {
            Some(information) => reader.read_indirect(information.id()).ok(),
            None => reader.lenient(&self.document().origin().trailer().dictionary, b"Info"),
        };
        let Some(metadata) = metadata else {
            return Ok(None);
        };
        Ok(Some(DocumentMetadata {
            language: reader.lenient(&self.document.catalog()?, b"Lang"),
            ..metadata
        }))
    }

    /// Replaces the document's metadata. Without a language in `metadata`, the document keeps
    /// the one it declares. To change only some of it, start from what [`Self::metadata`]
    /// returns.
    ///
    /// The metadata stream is replaced as a whole, including properties that `metadata` has no
    /// field for. The new one claims no conformance to standards, since the changes may break
    /// them. An information dictionary is updated, but not added.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read or the document has no object numbers left.
    pub fn set_metadata(&mut self, metadata: &DocumentMetadata) -> WriteResult<()> {
        self.replace_metadata_stream(&XmpPacket::new(metadata, &[]))?;
        let objects = &mut self.document.assets.objects;
        let language = metadata.language.as_deref().map(TextString);
        let language = language
            .map(|language| language.to_pdf_object(objects))
            .transpose()?;
        self.document.edit_catalog(|catalog| {
            if let Some(language) = language {
                catalog.insert(b"Lang", language);
            }
        })?;
        self.update_information(metadata)
    }

    /// Changes the title and makes viewers show it instead of the name of the file. The other
    /// metadata stays.
    ///
    /// # Errors
    /// Fails as [`Self::set_metadata`] does.
    pub fn set_title(&mut self, title: &str) -> WriteResult<()> {
        let metadata = DocumentMetadata {
            title: Some(title.to_owned()),
            ..self.metadata()?.unwrap_or_default()
        };
        let packet = self.document.metadata_stream()?.and_then(|stream| {
            stream.with_properties(DUBLIN_CORE, &["dc:title"], |properties| {
                properties.localized("dc:title", title);
            })
        });
        match packet {
            Some(packet) => {
                self.replace_metadata_stream(&packet)?;
                self.update_information(&metadata)?;
            }
            None => self.set_metadata(&metadata)?,
        }
        self.document.show_title()
    }

    /// Declares in the metadata that the document meets `standard`, which is one about
    /// accessibility.
    ///
    /// This is a claim of the caller. It does not check anything:
    /// [`Self::check_accessibility`] finds what a program can, and a person has to judge the rest.
    ///
    /// # Errors
    /// Fails when `standard` is not about accessibility, and as [`Self::set_metadata`] does.
    pub fn declare_accessibility(&mut self, standard: Conformance) -> WriteResult<()> {
        if !standard.is_accessible() {
            return Err(WriteError::NotAnAccessibilityStandard);
        }
        let known = self.document.metadata_stream()?;
        let packet = known.and_then(|stream| {
            let names = ["pdfuaid:part", "pdfuaid:rev"];
            stream.with_properties(PDF_UA, &names, |properties| properties.standard(standard))
        });
        let packet = match packet {
            Some(packet) => packet,
            None => XmpPacket::new(&self.metadata()?.unwrap_or_default(), &[standard]),
        };
        self.replace_metadata_stream(&packet)
    }

    /// Finds what keeps people from reading the document as edited so far, by the rules of
    /// `standard`, and what a person has to look at to tell.
    ///
    /// That nothing breaks the standard here does not prove that the document meets it.
    ///
    /// # Errors
    /// Fails when `standard` is not about accessibility, or the document cannot be read.
    pub fn check_accessibility(
        &mut self,
        standard: Conformance,
    ) -> WriteResult<Vec<AccessibilityFinding>> {
        if !standard.is_accessible() {
            return Err(WriteError::NotAnAccessibilityStandard);
        }
        // Writes what is only written at the end into a copy.
        let mut written = self.clone();
        written.finish()?;
        let structure = written.structure()?;
        let fonts = Arc::clone(&self.font_system);
        AccessibilityCheck::new(standard, structure, written.pages()?, &fonts).run()
    }

    /// Makes `packet` the metadata stream of the document.
    fn replace_metadata_stream(&mut self, packet: &XmpPacket) -> WriteResult<()> {
        let objects = &mut self.document.assets.objects;
        let stream = match self.metadata_stream {
            Some(stream) => {
                objects.fill(stream, packet)?;
                stream
            }
            None => *self.metadata_stream.insert(objects.add(packet)?),
        };
        self.document.edit_catalog(|catalog| {
            catalog.insert(b"Metadata", ObjectVariant::Reference(stream.id()));
        })
    }

    /// Makes the information dictionary say what `metadata` does, if the document has one.
    fn update_information(&mut self, metadata: &DocumentMetadata) -> WriteResult<()> {
        let Some(target) = self.information_object()? else {
            return Ok(());
        };
        // An unreadable dictionary has nothing to keep.
        let entries = self.document.reader().read_indirect(target.id());
        let objects = &mut self.document.assets.objects;
        let entries = metadata.update_information(entries.unwrap_or_default(), objects)?;
        objects.replace(target.id(), ObjectVariant::Dictionary(entries));
        Ok(())
    }

    /// The object holding the information dictionary, if the document has one. A dictionary
    /// that the trailer holds itself, instead of referring to it, is moved to a new object.
    fn information_object(&mut self) -> WriteResult<Option<ObjectRef<DocumentMetadata>>> {
        if self.information.is_none() {
            let trailer = &self.document().origin().trailer().dictionary;
            let Some(direct) = self.document.reader().lenient(trailer, b"Info") else {
                return Ok(None);
            };
            let objects = &mut self.document.assets.objects;
            let id = objects.allocate()?;
            objects.replace(id, ObjectVariant::Dictionary(direct));
            self.information = Some(ObjectRef::from_id(id));
        }
        Ok(self.information)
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
        let EditedDocument { source, assets, .. } = self.document;
        FileWriter::new(FileRevision::Update(source.origin()), entropy).write(
            assets.objects,
            roots,
            output,
        )
    }

    /// Writes the original file followed by the changes and a signature over all of it, which
    /// `signer` makes.
    ///
    /// # Errors
    /// Fails as [`Self::prepare_signature`] does, or when `signer` or `output` does.
    pub fn save_incremental_signed(
        self,
        request: &SignatureRequest,
        signer: &dyn Signer,
        entropy: &mut dyn EntropySource,
        mut output: impl io::Write,
    ) -> WriteResult<()> {
        let prepared = self.prepare_signature(request, signer.max_signature_len(), entropy)?;
        output.write_all(&prepared.sign(signer)?)?;
        output.flush()?;
        Ok(())
    }

    /// Writes the original file followed by the changes to memory, with room for a signature of
    /// `reserved_len` bytes over all of it, which the host makes afterwards.
    ///
    /// # Errors
    /// Fails as [`Self::save_incremental`] does. Also fails when the field to sign holds a
    /// signature or is of another type, when a certifying signature would not be the first, or
    /// when a new field is needed and the document has no pages.
    pub fn prepare_signature(
        mut self,
        request: &SignatureRequest,
        reserved_len: usize,
        entropy: &mut dyn EntropySource,
    ) -> WriteResult<PreparedSignature> {
        let object = SignatureEditor::new(self.pages()?)?.add(request)?;
        let signing = Signing {
            object,
            reserved_len,
        };
        let roots = self.finish()?;
        let EditedDocument { source, assets, .. } = self.document;
        FileWriter::new(FileRevision::Update(source.origin()), entropy).prepare(
            assets.objects,
            roots,
            signing,
        )
    }

    /// What saving the changes with [`Self::save_incremental`] means for each signature that the
    /// document was read with. [`Self::save_rewritten`] keeps none of them intact.
    ///
    /// This does not tell whether the signatures are valid now, or what was changed after
    /// signing before.
    ///
    /// # Errors
    /// Fails when the changes cannot be written.
    pub fn signature_impacts(&self) -> WriteResult<Vec<SignatureImpact>> {
        let mut edited = self.clone();
        let roots = edited.finish()?;
        let source = &edited.document.source;
        let mut trailer = (*source.origin().trailer().dictionary).clone();
        if let Some(information) = roots.information {
            trailer.insert(b"Info", ObjectVariant::Reference(information.id()));
        }
        let pending = PendingChanges {
            document: source,
            edited: DocumentState::new(edited.document.objects(), &trailer),
        };
        Ok(pending.impacts())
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
        let roots = self.finish_detached()?;
        self.write_copy(roots, options, entropy, output)
    }

    /// Writes a new file without what `redaction` asks to remove, and returns what was removed.
    ///
    /// The file is complete: it has no earlier revisions and no unreachable objects, also when the
    /// original was encrypted. Before anything is written to `output`, the new file is read again
    /// and searched for what had to be removed. The [crate documentation](crate#redaction)
    /// describes what is removed and what the result can still tell.
    ///
    /// Existing signatures become invalid, and the original encryption is replaced by the one in
    /// `options`.
    ///
    /// # Errors
    /// Fails with [`WriteError::Redaction`] and every reason when something cannot be removed or
    /// checked, or needs a decision that `redaction` does not make. Also fails as
    /// [`Self::save_rewritten`] does.
    pub fn save_redacted(
        mut self,
        redaction: &Redaction,
        options: &SaveOptions,
        entropy: &mut dyn EntropySource,
        mut output: impl io::Write,
    ) -> WriteResult<RedactionReport> {
        if !options.conformance.is_empty() {
            return Err(WriteError::UnverifiableConformance);
        }
        let is_unprotected = self.is_encrypted() && options.encryption.is_none();
        let roots = self.finish_detached()?;
        // What was edited is in the objects now.
        self.page_tree = None;
        let fonts = Arc::clone(&self.font_system);
        let pages = self.pages()?;
        let mut redactor = Redactor::new(redaction, pages.tree.pages().len(), &fonts);
        if is_unprotected && !redaction.decrypts {
            redactor
                .findings
                .add_problem(RedactionProblem::LostEncryption);
        }
        if !redactor.findings.problems.is_empty() {
            return Err(WriteError::Redaction(redactor.findings.problems));
        }
        pages.tree.write(&mut pages.document.assets.objects)?;
        redactor.run(pages)?;
        let mut findings = redactor.findings;

        let mut file = Vec::new();
        self.write_copy(roots, options, entropy, &mut file)?;
        let file = Bytes::from(file);
        let password = options.encryption.as_ref();
        let password = password.map(|settings| settings.owner_password.as_bytes());
        RedactionCheck {
            redaction,
            findings: &mut findings,
            fonts: &fonts,
        }
        .run(file.clone(), password);
        if !findings.problems.is_empty() {
            return Err(WriteError::Redaction(findings.problems));
        }
        output.write_all(&file)?;
        output.flush()?;
        Ok(findings.report)
    }

    /// Finishes editing for a new file, which has nothing that belongs to the original one.
    fn finish_detached(&mut self) -> WriteResult<DocumentRoots> {
        self.document.edit_catalog(|catalog| {
            // The header states the version, and the permissions belong to signatures.
            catalog.take(b"Version");
            catalog.take(b"Perms");
        })?;
        // The new trailer keeps nothing of the old one.
        self.information_object()?;
        self.finish()
    }

    /// Writes a new file with the objects reachable from `roots`.
    fn write_copy(
        &self,
        roots: DocumentRoots,
        options: &SaveOptions,
        entropy: &mut dyn EntropySource,
        output: impl io::Write,
    ) -> WriteResult<()> {
        let CopiedDocument { objects, roots } =
            CopiedDocument::new(self.document.objects(), roots)?;
        FileWriter::new(FileRevision::Complete(options), entropy).write(objects, roots, output)
    }

    /// The pages, with their tree read on first use.
    pub(crate) fn pages(&mut self) -> WriteResult<PageEditor<'_>> {
        let tree = match &mut self.page_tree {
            Some(tree) => tree,
            unread => unread.insert(EditedPageTree::load(&mut self.document.editor())?),
        };
        Ok(PageEditor {
            document: &mut self.document,
            tree,
        })
    }

    /// Writes the changed page tree and named destinations, the added fonts and the structure
    /// into the object store, and returns what the trailer refers to.
    fn finish(&mut self) -> WriteResult<DocumentRoots> {
        if !self.annotation_orders.is_empty() {
            let baseline = AnnotationBaseline::read(&self.document.source, &[])?;
            self.write_annotations(&baseline, baseline.data(), None)?;
        }
        let DocumentAssets {
            objects,
            fonts,
            structure,
            ..
        } = &mut self.document.assets;
        if let Some(tree) = &self.page_tree {
            tree.write(objects)?;
        }
        fonts.finish(objects)?;
        let added = mem::take(structure);
        if let Some(destinations) = &self.destinations {
            destinations.write(&mut self.document.editor())?;
        }
        if !added.is_empty() {
            self.document.add_structure(&added)?;
        }
        Ok(DocumentRoots {
            catalog: ObjectRef::from_id(self.document.objects().catalog_object()?),
            information: self.information,
        })
    }
}
