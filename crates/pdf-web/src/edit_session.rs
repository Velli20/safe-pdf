//! The changes made to an open document.

use std::sync::Arc;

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
    annotation_overlay::WebAnnotationOverlay, browser_entropy::BrowserEntropy,
    content_command::WebContentCommand, error::WebResult, viewport::WebViewport,
};

/// Remembers the changes to the pages, annotations and fields of a document in one order.
///
/// Pages are changed in one live document, of which only the changed ones are read again.
/// Annotations and fields are kept in a [`WebAnnotationOverlay`], which has to be the same one in
/// every call. A file is written only when saving.
pub struct EditSession {
    /// The document and the changes.
    history: EditHistory<PageEdit>,
    /// Loads the fonts of the document.
    fonts: Arc<FontSystem>,
}

/// A change to one page.
struct PageEdit {
    /// The index of the page.
    page: u32,
    /// The change.
    change: PageChange,
}

/// What is changed on a page.
enum PageChange {
    /// Its objects, as the host requested.
    Content {
        command: WebContentCommand,
        /// Where the page was displayed then.
        page_to_device: Transform,
    },
    /// An image is drawn instead of the one with this identity.
    Image {
        object: usize,
        image: Box<ImageXObject>,
    },
}

/// The pages that undoing a step or making it again changed.
pub struct EditedPages {
    /// Those that draw something else.
    pub content: Vec<EditedPage>,
    /// The indices of those with other annotations or field values.
    pub annotations: Vec<u32>,
}

/// A page after a change to it was made or undone.
pub struct EditedPage {
    /// The index of the page.
    pub index: u32,
    /// The page as it is now.
    pub page: RevisedPage,
}

impl EditSession {
    /// Starts without changes to `document`.
    pub fn new(document: Arc<PdfDocument>, fonts: Arc<FontSystem>) -> Self {
        let editor = DocumentEditor::new(document).with_font_system(Arc::clone(&fonts));
        Self {
            history: EditHistory::new(editor),
            fonts,
        }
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
        let change = PageChange::Content {
            command,
            page_to_device: *page_to_device,
        };
        self.change_page(PageEdit { page, change })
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
        let change = PageChange::Image { object, image };
        self.change_page(PageEdit { page, change })
    }

    /// Makes `edit`, and reads the page it changes.
    fn change_page(&mut self, edit: PageEdit) -> WebResult<EditedPage> {
        let index = edit.page;
        self.history
            .apply(edit, |editor, _| EditedPage::read(editor, index))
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
        self.history
            .edit_annotations(overlay.core_mut(), |annotations| {
                Ok(annotations.accept_event(request, viewport_revision, page_bounds)?)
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
        self.history
            .edit_annotations(overlay.core_mut(), |annotations| {
                Ok(annotations.perform_action(id, trigger)?)
            })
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
        self.history.undo(overlay.core_mut(), EditedPages::read)
    }

    /// Makes the step again that was undone last; `None` when there is none.
    ///
    /// # Errors
    /// Fails without changing anything when a page cannot be read.
    pub fn redo(&mut self, overlay: &mut WebAnnotationOverlay) -> WebResult<Option<EditedPages>> {
        self.history.redo(overlay.core_mut(), EditedPages::read)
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
    /// Reads the `changed` pages from the document of `editor`. No [`PageEdit`] moves pages.
    fn read(editor: &mut DocumentEditor, changed: &ChangedPages) -> WebResult<Self> {
        let content = changed.changed_content().map(|index| {
            let index = u32::try_from(index).map_err(WriteError::from)?;
            EditedPage::read(editor, index)
        });
        Ok(Self {
            content: content.collect::<WebResult<_>>()?,
            annotations: changed.changed_annotations().collect(),
        })
    }
}

impl EditedPage {
    /// Reads the page at `index` from the document of `editor`.
    fn read(editor: &mut DocumentEditor, index: u32) -> WebResult<Self> {
        let position = usize::try_from(index).map_err(WriteError::from)?;
        let page = editor.revised_page(position)?;
        Ok(Self { index, page })
    }
}

impl PageEdit {
    /// The index of the page in the document.
    fn page_index(&self) -> WriteResult<usize> {
        Ok(usize::try_from(self.page)?)
    }
}

impl DocumentChange for PageEdit {
    fn apply(&self, editor: &mut DocumentEditor) -> WriteResult<()> {
        let page = self.page_index()?;
        match &self.change {
            PageChange::Content {
                command,
                page_to_device,
            } => editor.edit_page_content(page, |page| command.apply(page, page_to_device)),
            PageChange::Image { object, image } => {
                let image = editor.assets().objects.add(image.as_ref())?;
                editor.edit_page_content(page, |page| {
                    page.replace_image(PageObjectId(*object), image, ImageFit::Contain)
                })
            }
        }
    }

    fn changed_pages(&self) -> ChangedPages {
        // An index that is out of range fails to be changed.
        self.page_index()
            .map(ChangedPages::content)
            .unwrap_or_default()
    }
}
