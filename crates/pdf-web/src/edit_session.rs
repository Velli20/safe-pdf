//! The changes made to an open document.

use std::{cell::OnceCell, collections::BTreeSet, sync::Arc};

use pdf_annotation_core::{
    ActionReceipt, ActionTrigger, AnnotationCommandRequest, AnnotationReceipt, RecordedOperations,
    SourceAnnotation,
    commands::{AnnotationCommand, Operation},
    events::Change,
    models::{AnnotationId, PageIndex},
    pdf_data::AnnotationDestination,
};
use pdf_document::{
    document::PdfDocument, document_destinations::ResolvedDestination,
    document_outline::DocumentOutline, revised_page::RevisedPage,
};
use pdf_font::Standard14Font;
use pdf_graphics::{rect::Rect, transform::Transform};
use pdf_optional_content::OptionalContentProperties;
use pdf_text_engine::FontSystem;
use pdf_writer::{
    AppliedChange, ChangedPages, DocumentEditor, EditHistory, EditList, EditListError,
    EmbeddedFont, ObjectRef, SaveOptions, SourceFingerprint, WriteError,
};

use crate::{
    annotation_overlay::WebAnnotationOverlay,
    browser_entropy::BrowserEntropy,
    content_command::WebContentCommand,
    copied_pages::CopiedPages,
    document_edit::{DocumentEdit, ImageFile},
    error::{WebError, WebResult},
    new_content::NewTextFonts,
    page_command::{PageArrangement, WebPageCommand},
    page_order::PageOrder,
    saved_edits::{SavedEdit, SavedEdits},
    text_markup_command::{CreatedMarkup, PageTextArea, WebTextMarkup},
    viewport::WebViewport,
};

/// Remembers the changes to the pages, annotations and fields of a document in one order.
///
/// Pages are changed in one live document, of which only the changed ones are read again.
/// Annotations and fields are kept in a [`WebAnnotationOverlay`], which has to be the same one in
/// every call. A file is written only when saving.
///
/// Pages are given by their numbers, which [`PageOrder`] describes.
pub struct EditSession {
    /// The document and the changes.
    history: EditHistory<DocumentEdit>,
    /// The pages as they are now.
    order: PageOrder,
    /// The numbers of the pages that were ever changed or added, including by undone changes. All
    /// others are as they were read.
    edited: BTreeSet<u32>,
    /// The fonts for new text.
    fonts: NewTextFonts,
    /// Tells the file of the document from others, once that was needed.
    source: OnceCell<SourceFingerprint>,
}

/// A session with the changes of an earlier one.
pub struct RestoredSession {
    /// The session.
    pub session: EditSession,
    /// The annotations and fields to use it with.
    pub overlay: WebAnnotationOverlay,
    /// The pages that are not as they were opened.
    pub pages: EditedPages,
}

/// The pages that a change, or undoing it or making it again, affected.
#[derive(Default)]
pub struct EditedPages {
    /// Those that draw something else.
    pub content: Vec<EditedPage>,
    /// The numbers of those with other annotations or field values.
    pub annotations: Vec<u32>,
    /// The numbers of those that are new, or were removed before and are back.
    pub restored: Vec<u32>,
    /// All pages, if they may have changed.
    pub listing: Option<PageListing>,
}

/// The pages of a document and the layers they can be on.
pub struct PageListing {
    /// The order of the pages.
    pub order: PageOrder,
    /// The declared optional content.
    pub layers: OptionalContentProperties,
}

/// The pages after others were added as copies.
pub struct AddedPages {
    /// The pages that the step affected.
    pub edited: EditedPages,
    /// The copies.
    pub copies: CopiedPages,
}

/// A page after a change to it was made or undone.
pub struct EditedPage {
    /// The number of the page.
    pub number: u32,
    /// The page as it is now.
    pub page: RevisedPage,
}

impl EditSession {
    /// Starts without changes to `document`.
    ///
    /// # Errors
    /// Fails when it has too many pages.
    pub fn new(document: Arc<PdfDocument>, fonts: Arc<FontSystem>) -> WebResult<Self> {
        let count = u32::try_from(document.page_count()).map_err(WriteError::from)?;
        let editor = DocumentEditor::new(document).with_font_system(Arc::clone(&fonts));
        Ok(Self {
            history: EditHistory::new(editor),
            order: PageOrder::unchanged(count),
            edited: BTreeSet::new(),
            fonts: NewTextFonts::new(fonts),
            source: OnceCell::new(),
        })
    }

    /// Starts with the changes that [`Self::save_edits`] stored in `list`, which were made to the
    /// same file as that of `document`. `passwords` are tried on the encrypted files that pages
    /// were imported from.
    ///
    /// # Errors
    /// Fails when `list` is damaged, of an unsupported version or for another file, or when no
    /// password opens an imported file.
    pub fn restore(
        document: Arc<PdfDocument>,
        fonts: Arc<FontSystem>,
        list: Vec<u8>,
        passwords: &[String],
    ) -> WebResult<RestoredSession> {
        let mut overlay = WebAnnotationOverlay::new(&document)?;
        let mut session = Self::new(document, fonts)?;
        let EditList { manifest, files } =
            EditList::<SavedEdits>::decode(list.into(), session.source())?;
        let opened = session.order.clone();

        for font in &manifest.fonts {
            session.fonts.add(files.get(*font)?.clone())?;
        }
        let count = manifest.steps.len();
        for step in manifest.steps {
            session.begin_group();
            for edit in step {
                match edit {
                    SavedEdit::Change { change, identities } => {
                        if let Some(identities) = identities {
                            overlay.core_mut().skip_identities(identities)?;
                        }
                        let edit = change.into_edit(&files, &session.fonts, passwords)?;
                        session.repeat_change(&mut overlay, edit)?;
                    }
                    SavedEdit::Annotations(operations) => {
                        session.repeat_operations(&mut overlay, operations)?;
                    }
                }
            }
            session.end_group();
        }
        if session.history.recorded_steps().count() != count {
            return Err(EditListError::Damaged.into());
        }
        for _ in 0..manifest.undone {
            session.undo(&mut overlay)?.ok_or(EditListError::Damaged)?;
        }

        let mut editor = session.history.editor().clone();
        let all = ChangedPages::moved_from(0);
        let pages = EditedPages::read(&mut editor, &all, &opened, &session.edited)?;
        Ok(RestoredSession {
            session,
            overlay,
            pages,
        })
    }

    /// Stores the changes, including undone ones, and the added fonts, so that
    /// [`Self::restore`] can continue with them. The document is not part of it.
    ///
    /// The result is not encrypted, also when the document is, and has all added text, field
    /// values and files in it. Files that pages were imported from are kept as they are, and
    /// passwords are not stored. The visibility of optional content and an open group are left
    /// out.
    ///
    /// # Errors
    /// Fails when a change cannot be encoded.
    pub fn save_edits(&self) -> WebResult<Vec<u8>> {
        let list = SavedEdits::list(&self.history, &self.fonts);
        Ok(list.encode(self.source())?)
    }

    /// Tells the file of the document from others.
    fn source(&self) -> &SourceFingerprint {
        self.source.get_or_init(|| {
            let document = self.history.editor().document();
            SourceFingerprint::of(document.origin().bytes())
        })
    }

    /// Makes `edit` as in an earlier session.
    fn repeat_change(
        &mut self,
        overlay: &mut WebAnnotationOverlay,
        edit: DocumentEdit,
    ) -> WebResult<()> {
        match edit {
            DocumentEdit::Content { page, .. }
            | DocumentEdit::Image { page, .. }
            | DocumentEdit::NewImage { page, .. } => {
                self.edited.insert(self.order.number(page)?);
                self.history.apply(edit, |_, _| Ok(()))
            }
            DocumentEdit::Arrangement(arrangement) => {
                self.arrange_pages(overlay, arrangement).map(drop)
            }
            DocumentEdit::Duplicate { .. } | DocumentEdit::Import { .. } => {
                self.add_pages(overlay, edit).map(drop)
            }
        }
    }

    /// Edits annotations and fields as in an earlier session.
    fn repeat_operations(
        &mut self,
        overlay: &mut WebAnnotationOverlay,
        recorded: RecordedOperations,
    ) -> WebResult<()> {
        let RecordedOperations {
            identities,
            operations,
        } = recorded;
        overlay.core_mut().skip_identities(identities)?;
        for operation in operations {
            let request = AnnotationCommandRequest {
                target: None,
                command: AnnotationCommand {
                    expected_revision: overlay.core_mut().revision(),
                    operation,
                },
            };
            self.edit_annotation(overlay, request, None, None)?;
        }
        Ok(())
    }

    /// The pages as they are now.
    pub fn page_order(&self) -> &PageOrder {
        &self.order
    }

    /// The bookmarks of the document as it is now, with the current indices of the pages they
    /// lead to.
    ///
    /// # Errors
    /// Fails when the catalog or page tree cannot be read.
    pub fn outline(&self) -> WebResult<DocumentOutline> {
        // Reading does not change the document, but can load its page tree.
        Ok(self.history.editor().clone().outline()?)
    }

    /// The place that `destination` stands for in the document as it is now, with the current
    /// index of its page; `None` when there is no such place, or not any more.
    ///
    /// # Errors
    /// Fails when the catalog or page tree cannot be read.
    pub fn resolve_destination(
        &self,
        destination: &AnnotationDestination,
    ) -> WebResult<Option<ResolvedDestination>> {
        let mut editor = self.history.editor().clone();
        Ok(editor.resolve_destination(destination)?)
    }

    /// Adds a TrueType or OpenType font `file` for new text, and returns the number that
    /// [`WebFont::Added`](crate::new_content::WebFont::Added) takes. This is no step to undo.
    ///
    /// # Errors
    /// Fails when it cannot be embedded in documents.
    pub fn add_font(&mut self, file: Vec<u8>) -> WebResult<usize> {
        self.fonts.add(file.into())
    }

    /// Changes the page `page`, which `page_to_device` places in device coordinates.
    ///
    /// # Errors
    /// Fails without changing anything when the change is not possible.
    pub fn apply(
        &mut self,
        page: u32,
        command: WebContentCommand,
        page_to_device: &Transform,
    ) -> WebResult<EditedPage> {
        let edit = DocumentEdit::Content {
            page: self.order.position(page)?,
            fonts: command.prepare(&self.fonts)?,
            command,
            page_to_device: *page_to_device,
        };
        self.change_page(page, edit)
    }

    /// Draws the JPEG, JPEG 2000 or PNG `file` in the place of the image `object` on `page`.
    ///
    /// # Errors
    /// Fails without changing anything when that is not possible.
    pub fn replace_image(
        &mut self,
        page: u32,
        object: usize,
        file: Vec<u8>,
    ) -> WebResult<EditedPage> {
        let image = ImageFile::read(file.into())?;
        let edit = DocumentEdit::Image {
            page: self.order.position(page)?,
            object,
            image,
        };
        self.change_page(page, edit)
    }

    /// Adds the JPEG, JPEG 2000 or PNG `file` above the content of `page`, which `page_to_device`
    /// places in device coordinates. The image keeps its proportions in the middle of the
    /// rectangle with the left, top, right and bottom edges `bounds`, and is upright when the page
    /// is displayed.
    ///
    /// # Errors
    /// Fails without changing anything when that is not possible.
    pub fn add_image(
        &mut self,
        page: u32,
        file: Vec<u8>,
        bounds: [f32; 4],
        page_to_device: &Transform,
    ) -> WebResult<EditedPage> {
        let image = ImageFile::read(file.into())?;
        let edit = DocumentEdit::NewImage {
            page: self.order.position(page)?,
            bounds: page_to_device.inverse_map_rect(&Rect::from(bounds))?,
            image,
        };
        self.change_page(page, edit)
    }

    /// Makes `edit`, and reads the page `number` that it changes.
    fn change_page(&mut self, number: u32, edit: DocumentEdit) -> WebResult<EditedPage> {
        let position = self.order.position(number)?;
        let page = self
            .history
            .apply(edit, |editor, _| EditedPage::read(editor, number, position))?;
        self.edited.insert(number);
        Ok(page)
    }

    /// Moves, turns, crops or removes pages. `page_to_device` places the page that a crop is
    /// for. A command that leaves everything as it is is no step to undo.
    ///
    /// # Errors
    /// Fails without changing anything when the change is not possible.
    pub fn change_pages(
        &mut self,
        overlay: &mut WebAnnotationOverlay,
        command: &WebPageCommand,
        page_to_device: Option<&Transform>,
    ) -> WebResult<EditedPages> {
        let arrangement = command.arrangement(&self.order, page_to_device)?;
        if arrangement.is_empty() {
            return Ok(EditedPages::default());
        }
        self.arrange_pages(overlay, arrangement)
    }

    /// Makes the change `arrangement`, and reads the pages that it changes.
    fn arrange_pages(
        &mut self,
        overlay: &mut WebAnnotationOverlay,
        arrangement: PageArrangement,
    ) -> WebResult<EditedPages> {
        let redrawn = arrangement.redrawn_pages(&self.order)?;
        let edit = DocumentEdit::Arrangement(arrangement);
        let (order, edited) = (&self.order, &self.edited);
        let pages = self.history.apply(edit, |editor, changed| {
            EditedPages::read(editor, changed, order, edited)
        })?;
        self.edited.extend(redrawn);
        self.follow(&pages, overlay);
        Ok(pages)
    }

    /// Inserts a copy of the page `page` after it. Its annotations and fields are as they are in
    /// `overlay` now, but the fields are independent of the originals.
    ///
    /// # Errors
    /// Fails without changing anything when there is no such page or it cannot be read.
    pub fn duplicate_page(
        &mut self,
        overlay: &mut WebAnnotationOverlay,
        page: u32,
    ) -> WebResult<AddedPages> {
        let edit = DocumentEdit::Duplicate {
            page: self.order.position(page)?,
        };
        self.add_pages(overlay, edit)
    }

    /// Inserts copies of the pages of `source` at the indices `pages`, or of all, before the
    /// page at the current index `index`, or at the end when `index` is the page count.
    /// `source` is kept as long as the step can be undone or made again.
    ///
    /// # Errors
    /// Fails without changing anything when `index` is past the end, `source` has no such page
    /// or it is listed twice, or something cannot be read.
    pub fn import_pages(
        &mut self,
        overlay: &mut WebAnnotationOverlay,
        index: usize,
        source: Arc<PdfDocument>,
        pages: Option<Vec<usize>>,
    ) -> WebResult<AddedPages> {
        let pages = pages.unwrap_or_else(|| (0..source.page_count()).collect());
        if pages.is_empty() {
            return Err(WebError::InvalidInput("no pages"));
        }
        let edit = DocumentEdit::Import {
            index,
            source,
            pages,
        };
        self.add_pages(overlay, edit)
    }

    /// Makes `edit`, which adds pages, and adds their annotations to those in `overlay`.
    fn add_pages(
        &mut self,
        overlay: &mut WebAnnotationOverlay,
        edit: DocumentEdit,
    ) -> WebResult<AddedPages> {
        let count = edit.added_page_count();
        let original = match &edit {
            DocumentEdit::Duplicate { page } => Some(self.order.number(*page)?),
            _ => None,
        };
        let first = overlay.core_mut().page_count();
        let end = u32::try_from(count)
            .ok()
            .and_then(|count| first.checked_add(count))
            .ok_or(WebError::ResourceLimit)?;
        let added = first..end;
        // Numbers of undone or failed additions may stay here.
        self.edited.extend(added.clone());

        let (order, edited) = (&self.order, &self.edited);
        let pages = self.history.apply_with_annotations(
            edit,
            overlay.core_mut(),
            |applied, annotations| {
                let AppliedChange {
                    editor,
                    pages,
                    outcome,
                } = applied;
                let edited = EditedPages::read(editor, pages, order, edited)?;
                let copies: Vec<_> = edited
                    .content
                    .iter()
                    .filter(|page| added.contains(&page.number))
                    .collect();
                let sources: Vec<_> = copies.iter().map(|page| page.annotations()).collect();
                let numbers = copies.iter().map(|page| page.number);
                if sources.len() != count || !numbers.clone().eq(added.clone()) {
                    return Err(WebError::InvalidInput("page numbers"));
                }
                let adopted = match (original, sources.as_slice()) {
                    (Some(original), [copy]) => annotations.adopt_copy(copy, original)?,
                    _ => annotations.adopt_pages(sources)?,
                };
                if adopted != first {
                    return Err(WebError::InvalidInput("page numbers"));
                }
                let copies = CopiedPages::new(numbers.collect(), outcome.unwrap_or_default());
                Ok(AddedPages { edited, copies })
            },
        )?;
        self.follow(&pages.edited, overlay);
        Ok(pages)
    }

    /// Takes over the pages, and their layers in `overlay`, after a step.
    fn follow(&mut self, pages: &EditedPages, overlay: &mut WebAnnotationOverlay) {
        if let Some(listing) = &pages.listing {
            self.order = listing.order.clone();
            overlay
                .core_mut()
                .redeclare_optional_content(&listing.layers);
        }
    }

    /// Makes one edit of an annotation or field in `overlay`. One from a control on a page needs
    /// the `viewport` that page is mounted in, and one that drags needs its `page_bounds`, which
    /// it is kept in.
    ///
    /// # Errors
    /// Fails without changing anything when the request is outdated, the edit is not possible or
    /// a new annotation is for a page that the document does not have.
    pub fn edit_annotation(
        &mut self,
        overlay: &mut WebAnnotationOverlay,
        request: AnnotationCommandRequest,
        viewport: Option<&WebViewport>,
        page_bounds: Option<Rect>,
    ) -> WebResult<AnnotationReceipt> {
        if let Operation::Create { annotation } = &request.command.operation {
            self.order.position(annotation.page.0)?;
        }
        let viewport_revision = viewport.map(WebViewport::revision);
        let mut receipt: AnnotationReceipt =
            self.history
                .edit_annotations(overlay.core_mut(), |annotations| {
                    WebResult::Ok(annotations.accept_event(
                        request,
                        viewport_revision,
                        page_bounds,
                    )?)
                })?;
        receipt.pages.retain(|page| self.order.contains(*page));
        Ok(receipt)
    }

    /// Marks the text in `areas` as `markup` says, with one annotation on each page. All of them
    /// are one step to undo. Without areas nothing changes.
    ///
    /// # Errors
    /// Fails without changing anything when the document does not have one of the pages, or an
    /// annotation is not valid.
    pub fn mark_text(
        &mut self,
        overlay: &mut WebAnnotationOverlay,
        markup: &WebTextMarkup,
        areas: Vec<PageTextArea>,
    ) -> WebResult<Vec<CreatedMarkup>> {
        for area in &areas {
            self.order.position(area.page)?;
        }
        self.history
            .edit_annotations(overlay.core_mut(), |annotations| {
                let mut created = Vec::with_capacity(areas.len());
                for PageTextArea { page, quads } in areas {
                    let color = markup.color();
                    let annotation =
                        markup
                            .kind
                            .annotation(PageIndex(page), quads, color, markup.opacity);
                    let request = AnnotationCommandRequest {
                        target: None,
                        command: AnnotationCommand {
                            expected_revision: annotations.revision(),
                            operation: Operation::Create { annotation },
                        },
                    };
                    let receipt = annotations.accept_event(request, None, None)?;
                    if let Change::Created(id) = receipt.event.change {
                        created.push(CreatedMarkup { page, id });
                    }
                }
                Ok(created)
            })
    }

    /// Runs the action that `trigger` selects on the annotation `id` of `overlay`. The
    /// annotations it hides or shows are one step to undo. The visibility of optional content is
    /// not part of the document, so changing that is none.
    ///
    /// # Errors
    /// Fails when there is no such annotation or it cannot be hidden or shown.
    pub fn perform_action(
        &mut self,
        overlay: &mut WebAnnotationOverlay,
        id: AnnotationId,
        trigger: ActionTrigger,
    ) -> WebResult<ActionReceipt> {
        let mut receipt: ActionReceipt = self
            .history
            .edit_annotations(overlay.core_mut(), |annotations| {
                WebResult::Ok(annotations.perform_action(id, trigger)?)
            })?;
        receipt.pages.retain(|page| self.order.contains(*page));
        Ok(receipt)
    }

    /// Makes the changes from now on one step to undo, until [`Self::end_group`], or a step is
    /// undone or made again.
    pub fn begin_group(&mut self) {
        self.history.begin_group();
    }

    /// Makes each change from now on a step of its own again.
    pub fn end_group(&mut self) {
        self.history.end_group();
    }

    /// Whether there is a step to undo.
    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    /// Whether there is an undone step.
    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    /// Undoes the last step; `None` when there is none.
    ///
    /// # Errors
    /// Fails without undoing it when a page cannot be read.
    pub fn undo(&mut self, overlay: &mut WebAnnotationOverlay) -> WebResult<Option<EditedPages>> {
        let (order, edited) = (&self.order, &self.edited);
        let pages = self.history.undo(overlay.core_mut(), |editor, changed| {
            EditedPages::read(editor, changed, order, edited)
        })?;
        if let Some(pages) = &pages {
            self.follow(pages, overlay);
        }
        Ok(pages)
    }

    /// Makes the step again that was undone last; `None` when there is none.
    ///
    /// # Errors
    /// Fails without changing anything when a page cannot be read.
    pub fn redo(&mut self, overlay: &mut WebAnnotationOverlay) -> WebResult<Option<EditedPages>> {
        let (order, edited) = (&self.order, &self.edited);
        let pages = self.history.redo(overlay.core_mut(), |editor, changed| {
            EditedPages::read(editor, changed, order, edited)
        })?;
        if let Some(pages) = &pages {
            self.follow(pages, overlay);
        }
        Ok(pages)
    }

    /// Writes the document with its changes and the annotations and field values of `overlay`.
    /// An encrypted file stays encrypted.
    ///
    /// # Errors
    /// Fails when a changed annotation or field cannot be written.
    pub fn save(&self, overlay: &WebAnnotationOverlay) -> WebResult<SavedDocument> {
        let mut editor = self.history.editor().clone();
        if self.history.has_annotation_changes() {
            let font = self.annotation_font(&mut editor)?;
            editor.apply_annotations(&overlay.snapshot(), font)?;
        }
        let is_encrypted = editor.is_encrypted();
        let mut file = Vec::new();
        if is_encrypted {
            editor.save_incremental(&mut BrowserEntropy, &mut file)?;
        } else {
            editor.save_rewritten(&SaveOptions::default(), &mut BrowserEntropy, &mut file)?;
        }
        Ok(SavedDocument {
            file,
            keeps_removed_content: is_encrypted,
        })
    }

    /// Embeds the font for the text of new appearances of annotations and fields.
    fn annotation_font(
        &self,
        editor: &mut DocumentEditor,
    ) -> WebResult<Option<ObjectRef<EmbeddedFont>>> {
        let Some(source) = self.fonts.bundled(Standard14Font::Helvetica)? else {
            return Ok(None);
        };
        Ok(Some(editor.assets().embed_font(source)?))
    }
}

/// A document written to memory.
pub struct SavedDocument {
    /// The file.
    pub file: Vec<u8>,
    /// Whether removed content can be recovered from it, as from the update of an encrypted
    /// file.
    pub keeps_removed_content: bool,
}

impl EditedPages {
    /// Reads the `changed` pages from the document of `editor`. `order` is that of the pages
    /// before, and `edited` are the numbers of those that can differ from how they were opened.
    fn read(
        editor: &mut DocumentEditor,
        changed: &ChangedPages,
        order: &PageOrder,
        edited: &BTreeSet<u32>,
    ) -> WebResult<Self> {
        let listing = match changed.first_moved() {
            Some(_) => Some(PageListing {
                order: PageOrder::read(editor)?,
                layers: editor.optional_content()?.unwrap_or_default(),
            }),
            None => None,
        };
        let is_changed = |position: usize, number: u32| match listing {
            // The step can have changed pages while they were at other indices.
            Some(_) => edited.contains(&number),
            None => changed.changed_content().any(|index| index == position),
        };
        let current = listing.as_ref().map_or(order, |listing| &listing.order);
        let content = current
            .numbers()
            .iter()
            .enumerate()
            .filter(|(position, number)| is_changed(*position, **number))
            .map(|(position, number)| EditedPage::read(editor, *number, position))
            .collect::<WebResult<_>>()?;
        let numbers = current.numbers().iter().copied();
        let restored = numbers.filter(|page| !order.contains(*page)).collect();
        let annotations = changed
            .changed_annotations()
            .filter(|page| current.contains(*page))
            .collect();
        Ok(Self {
            content,
            annotations,
            restored,
            listing,
        })
    }
}

impl EditedPage {
    /// Reads the page `number`, which is at `position` in the document of `editor`.
    fn read(editor: &mut DocumentEditor, number: u32, position: usize) -> WebResult<Self> {
        let page = editor.revised_page(position)?;
        Ok(Self { number, page })
    }

    /// The annotations it was read with.
    fn annotations(&self) -> &[SourceAnnotation] {
        self.page.page().annotations.as_deref().unwrap_or_default()
    }
}
