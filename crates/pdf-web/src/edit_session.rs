//! The changes made to an open document.

use std::sync::Arc;

use bytes::Bytes;
use pdf_document::{document::PdfDocument, reader::PdfReader};
use pdf_font::{
    FontSource, PdfFontSpec, Standard14Font, font::FontProgramFormat,
    simple_font_spec::SimpleFontSpec,
};
use pdf_graphics::transform::Transform;
use pdf_page_content::PageObjectId;
use pdf_text_engine::FontSystem;
use pdf_writer::{
    DocumentEditor, EmbeddedFont, ImageFit, ImageXObject, ObjectRef, SaveOptions, WriteResult,
};

use crate::{
    annotation_overlay::WebAnnotationOverlay,
    browser_entropy::BrowserEntropy,
    content_command::WebContentCommand,
    error::{WebError, WebResult},
};

/// Remembers the file a document was opened from and the changes to its pages.
///
/// Every version of the document is made from the original file by repeating the changes, so
/// undoing one only leaves it out.
pub struct EditSession {
    /// The original file.
    file: Bytes,
    /// The password it was opened with.
    password: Option<Vec<u8>>,
    /// Loads the fonts of the document.
    fonts: Arc<FontSystem>,
    /// The changes, including undone ones at the end.
    edits: Vec<PageEdit>,
    /// The number of changes that are not undone.
    applied: usize,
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

/// A new version of the document.
pub struct EditedVersion {
    /// The document.
    pub document: PdfDocument,
    /// The page that differs from the version before.
    pub page: u32,
}

impl EditSession {
    /// Starts without changes to `file`, opened with `password`, whose annotations `overlay`
    /// has just read.
    pub fn new(
        file: Bytes,
        password: Option<Vec<u8>>,
        fonts: Arc<FontSystem>,
        overlay: &WebAnnotationOverlay,
    ) -> Self {
        Self {
            file,
            password,
            fonts,
            edits: Vec::new(),
            applied: 0,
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
    ) -> WebResult<EditedVersion> {
        let change = PageChange::Content {
            command,
            page_to_device: *page_to_device,
        };
        self.add(PageEdit { page, change })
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
    ) -> WebResult<EditedVersion> {
        let image = Box::new(ImageXObject::from_file(file.into())?);
        let change = PageChange::Image { object, image };
        self.add(PageEdit { page, change })
    }

    /// Adds `edit` in the place of undone ones.
    fn add(&mut self, edit: PageEdit) -> WebResult<EditedVersion> {
        let page = edit.page;
        let undone = self.edits.split_off(self.applied);
        self.edits.push(edit);
        match self.version(self.edits.len()) {
            Ok(document) => {
                self.applied = self.edits.len();
                Ok(EditedVersion { document, page })
            }
            Err(error) => {
                self.edits.pop();
                self.edits.extend(undone);
                Err(error)
            }
        }
    }

    /// Whether there is a change to undo.
    pub fn can_undo(&self) -> bool {
        self.applied > 0
    }

    /// Whether there is an undone change.
    pub fn can_redo(&self) -> bool {
        self.applied < self.edits.len()
    }

    /// Undoes the last change; `None` when there is none.
    ///
    /// # Errors
    /// Fails without undoing it when the document cannot be read.
    pub fn undo(&mut self) -> WebResult<Option<EditedVersion>> {
        let Some(applied) = self.applied.checked_sub(1) else {
            return Ok(None);
        };
        self.go_to(applied, applied)
    }

    /// Makes the change again that was undone last; `None` when there is none.
    ///
    /// # Errors
    /// Fails without changing anything when the document cannot be read.
    pub fn redo(&mut self) -> WebResult<Option<EditedVersion>> {
        self.go_to(self.applied.saturating_add(1), self.applied)
    }

    /// Goes to the version with `applied` changes, which differs by the change `changed`.
    fn go_to(&mut self, applied: usize, changed: usize) -> WebResult<Option<EditedVersion>> {
        let Some(page) = self.edits.get(changed).map(|edit| edit.page) else {
            return Ok(None);
        };
        let document = self.version(applied)?;
        self.applied = applied;
        Ok(Some(EditedVersion { document, page }))
    }

    /// The document with the first `applied` changes. Its annotations are those of the file.
    fn version(&self, applied: usize) -> WebResult<PdfDocument> {
        if applied == 0 {
            return self.read();
        }
        let editor = self.replay(applied)?;
        let mut file = Vec::new();
        editor.save_rewritten(&SaveOptions::default(), &mut BrowserEntropy, &mut file)?;
        Ok(PdfReader.read_from_bytes(file, None)?)
    }

    /// Reads the original file.
    fn read(&self) -> WebResult<PdfDocument> {
        Ok(PdfReader.read_from_bytes(self.file.clone(), self.password.as_deref())?)
    }

    /// Makes the first `applied` changes to the original file.
    fn replay(&self, applied: usize) -> WebResult<DocumentEditor> {
        let mut editor =
            DocumentEditor::new(self.read()?).with_font_system(Arc::clone(&self.fonts));
        for edit in self.edits.iter().take(applied) {
            edit.apply(&mut editor)?;
        }
        Ok(editor)
    }

    /// Writes the document with its changes and the annotations and field values of `overlay`.
    /// An encrypted file stays encrypted.
    ///
    /// # Errors
    /// Fails when a changed annotation or field cannot be written.
    pub fn save(&self, overlay: &WebAnnotationOverlay) -> WebResult<SavedDocument> {
        let mut editor = self.replay(self.applied)?;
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

impl PageEdit {
    /// Makes the change to the document of `editor`.
    fn apply(&self, editor: &mut DocumentEditor) -> WebResult<()> {
        let page = usize::try_from(self.page).map_err(|_| WebError::ResourceLimit)?;
        let result: WriteResult<()> = match &self.change {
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
        };
        Ok(result?)
    }
}
