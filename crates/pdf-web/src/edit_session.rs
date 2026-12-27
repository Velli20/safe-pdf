//! The changes made to an open document.

use std::sync::Arc;

use pdf_document::{document::PdfDocument, revised_page::RevisedPage};
use pdf_font::{
    FontSource, PdfFontSpec, Standard14Font, font::FontProgramFormat,
    simple_font_spec::SimpleFontSpec,
};
use pdf_graphics::transform::Transform;
use pdf_page_content::PageObjectId;
use pdf_text_engine::FontSystem;
use pdf_writer::{
    DocumentChange, DocumentEditor, EditHistory, EmbeddedFont, ImageFit, ImageXObject, ObjectRef,
    SaveOptions, WriteError, WriteResult,
};

use crate::{
    annotation_overlay::WebAnnotationOverlay, browser_entropy::BrowserEntropy,
    content_command::WebContentCommand, error::WebResult,
};

/// Remembers the changes to the pages of a document.
///
/// They are made to one live document, of which only the changed page is read again. A file is
/// written only when saving.
pub struct EditSession {
    /// The document and the changes.
    history: EditHistory<PageEdit>,
    /// Loads the fonts of the document.
    fonts: Arc<FontSystem>,
    /// The revision of annotations and fields as they were read.
    annotation_revision: u32,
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

/// A page after a change to it was made or undone.
pub struct EditedPage {
    /// The index of the page.
    pub index: u32,
    /// The page as it is now.
    pub page: RevisedPage,
}

impl EditSession {
    /// Starts without changes to `document`, whose annotations `overlay` has just read.
    pub fn new(
        document: Arc<PdfDocument>,
        fonts: Arc<FontSystem>,
        overlay: &WebAnnotationOverlay,
    ) -> Self {
        let editor = DocumentEditor::new(document).with_font_system(Arc::clone(&fonts));
        Self {
            history: EditHistory::new(editor),
            fonts,
            annotation_revision: overlay.revision(),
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
        self.history
            .apply(PageEdit { page, change }, EditedPage::read)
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
        self.history
            .apply(PageEdit { page, change }, EditedPage::read)
    }

    /// Whether there is a change to undo.
    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    /// Whether there is an undone change.
    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    /// Undoes the last change; `None` when there is none.
    ///
    /// # Errors
    /// Fails without undoing it when the page cannot be read.
    pub fn undo(&mut self) -> WebResult<Option<EditedPage>> {
        self.history.undo(EditedPage::read)
    }

    /// Makes the change again that was undone last; `None` when there is none.
    ///
    /// # Errors
    /// Fails without changing anything when the page cannot be read.
    pub fn redo(&mut self) -> WebResult<Option<EditedPage>> {
        self.history.redo(EditedPage::read)
    }

    /// Writes the document with its changes and the annotations and field values of `overlay`.
    /// An encrypted file stays encrypted.
    ///
    /// # Errors
    /// Fails when a changed annotation or field cannot be written.
    pub fn save(&self, overlay: &WebAnnotationOverlay) -> WebResult<SavedDocument> {
        let mut editor = self.history.editor().clone();
        if overlay.revision() != self.annotation_revision {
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

impl EditedPage {
    /// Reads the page that `edit` changes from the document of `editor`.
    fn read(editor: &mut DocumentEditor, edit: &PageEdit) -> WebResult<Self> {
        let page = editor.revised_page(edit.page_index()?)?;
        Ok(Self {
            index: edit.page,
            page,
        })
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
}
