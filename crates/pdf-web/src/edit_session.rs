//! The changes made to an open document.

use std::{collections::BTreeSet, sync::Arc};

use pdf_annotation_core::{
    ActionReceipt, ActionTrigger, AnnotationCommandRequest, AnnotationReceipt, models::AnnotationId,
};
use pdf_document::{document::PdfDocument, revised_page::RevisedPage};
use pdf_font::{
    FontSource, PdfFontSpec, Standard14Font, font::FontProgramFormat,
    simple_font_spec::SimpleFontSpec,
};
use pdf_graphics::{rect::Rect, transform::Transform};
use pdf_page_content::PageObjectId;
use pdf_text_engine::FontSystem;
use pdf_writer::{
    ChangedPages, DocumentChange, DocumentEditor, EditHistory, EmbeddedFont, ImageFit,
    ImageXObject, ObjectRef, SaveOptions, WriteError, WriteResult,
};

use crate::{
    annotation_overlay::WebAnnotationOverlay,
    browser_entropy::BrowserEntropy,
    content_command::WebContentCommand,
    error::WebResult,
    page_command::{PageArrangement, WebPageCommand},
    page_order::PageOrder,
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
    /// The numbers of the pages that were ever changed, including by undone changes. All others
    /// are as they were read.
    edited: BTreeSet<u32>,
    /// Loads the fonts of the document.
    fonts: Arc<FontSystem>,
}

/// A change to the document, with pages given by the index they had then.
enum DocumentEdit {
    /// The objects of a page, as the host requested.
    Content {
        page: usize,
        command: WebContentCommand,
        /// Where the page was displayed then.
        page_to_device: Transform,
    },
    /// An image is drawn on a page instead of the one with the identity `object`.
    Image {
        page: usize,
        object: usize,
        image: Box<ImageXObject>,
    },
    /// The pages themselves.
    Arrangement(PageArrangement),
}

/// The pages that a change, or undoing it or making it again, affected.
#[derive(Default)]
pub struct EditedPages {
    /// Those that draw something else.
    pub content: Vec<EditedPage>,
    /// The numbers of those with other annotations or field values.
    pub annotations: Vec<u32>,
    /// The numbers of those that were removed before and are back.
    pub restored: Vec<u32>,
    /// The order of all pages, if it may have changed.
    pub order: Option<PageOrder>,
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
            fonts,
        })
    }

    /// The pages as they are now.
    pub fn page_order(&self) -> &PageOrder {
        &self.order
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
            command,
            page_to_device: *page_to_device,
        };
        self.change_page(page, edit)
    }

    /// Draws the JPEG or JPEG 2000 `file` in the place of the image `object` on `page`.
    ///
    /// # Errors
    /// Fails without changing anything when that is not possible.
    pub fn replace_image(
        &mut self,
        page: u32,
        object: usize,
        file: Vec<u8>,
    ) -> WebResult<EditedPage> {
        let image = Box::new(ImageXObject::from_file(file.into()).map_err(WriteError::from)?);
        let edit = DocumentEdit::Image {
            page: self.order.position(page)?,
            object,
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
        command: &WebPageCommand,
        page_to_device: Option<&Transform>,
    ) -> WebResult<EditedPages> {
        let arrangement = command.arrangement(&self.order, page_to_device)?;
        if arrangement.is_empty() {
            return Ok(EditedPages::default());
        }
        let edit = DocumentEdit::Arrangement(arrangement);
        let (order, edited) = (&self.order, &self.edited);
        let pages = self.history.apply(edit, |editor, changed| {
            EditedPages::read(editor, changed, order, edited)
        })?;
        self.edited.extend(command.redrawn_pages());
        self.follow(&pages);
        Ok(pages)
    }

    /// Takes over the order of the pages after a step.
    fn follow(&mut self, pages: &EditedPages) {
        if let Some(order) = &pages.order {
            self.order = order.clone();
        }
    }

    /// Makes one edit of an annotation or field in `overlay`. One from a control on a page needs
    /// the `viewport` that page is mounted in, and one that drags needs its `page_bounds`, which
    /// it is kept in.
    ///
    /// # Errors
    /// Fails without changing anything when the request is outdated or the edit not possible.
    pub fn edit_annotation(
        &mut self,
        overlay: &mut WebAnnotationOverlay,
        request: AnnotationCommandRequest,
        viewport: Option<&WebViewport>,
        page_bounds: Option<Rect>,
    ) -> WebResult<AnnotationReceipt> {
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
            self.follow(pages);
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
            self.follow(pages);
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
        let font = Standard14Font::Helvetica;
        let spec = Arc::new(PdfFontSpec::Simple(SimpleFontSpec::from(font)));
        let program = self
            .fonts
            .host_font_program(spec, &font.to_string(), None)?;
        let Some(program) = program else {
            return Ok(None);
        };
        let source = FontSource::Memory {
            data: program.into_data().into(),
            format: FontProgramFormat::OpenTypeCff,
            face_index: 0,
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
        let moved = match changed.first_moved() {
            Some(_) => Some(PageOrder::read(editor)?),
            None => None,
        };
        let is_changed = |position: usize, number: u32| match moved {
            // The step can have changed pages while they were at other indices.
            Some(_) => edited.contains(&number),
            None => changed.changed_content().any(|index| index == position),
        };
        let current = moved.as_ref().unwrap_or(order);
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
            order: moved,
        })
    }
}

impl EditedPage {
    /// Reads the page `number`, which is at `position` in the document of `editor`.
    fn read(editor: &mut DocumentEditor, number: u32, position: usize) -> WebResult<Self> {
        let page = editor.revised_page(position)?;
        Ok(Self { number, page })
    }
}

impl DocumentChange for DocumentEdit {
    fn apply(&self, editor: &mut DocumentEditor) -> WriteResult<()> {
        match self {
            Self::Content {
                page,
                command,
                page_to_device,
            } => editor.edit_page_content(*page, |page| command.apply(page, page_to_device)),
            Self::Image {
                page,
                object,
                image,
            } => {
                let image = editor.assets().objects.add(image.as_ref())?;
                editor.edit_page_content(*page, |page| {
                    page.replace_image(PageObjectId(*object), image, ImageFit::Contain)
                })
            }
            Self::Arrangement(arrangement) => arrangement.apply(editor),
        }
    }

    fn changed_pages(&self) -> ChangedPages {
        match self {
            Self::Content { page, .. } | Self::Image { page, .. } => ChangedPages::content(*page),
            Self::Arrangement(arrangement) => arrangement.changed_pages(),
        }
    }
}
