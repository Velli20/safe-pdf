//! Changing and saving documents.

use std::{io, sync::Arc};

use pdf_font::{FontSource, font::FontProgramFormat};
use pdf_object_reader::BoxedError;
use pdf_page_content::PageContent;
use pdf_text_engine::FontSystem;
use pdf_writer::{
    DocumentEditor, EmbeddedFont, EntropySource, ImageXObject, ObjectRef, PageContentEditor,
    SaveOptions, WriteResult,
};

use crate::Error;
use pdf_document::document::PdfDocument;

/// How an edited document is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveMode {
    /// As a new file, without the content that was removed. It is not encrypted.
    Rewritten,
    /// As the original file followed by the changes. It stays encrypted if it was, but removed
    /// content can be recovered from it.
    Incremental,
}

/// Changes an opened document. Made by [`Document::edit`](crate::Document::edit).
///
/// Pages are given by their zero-based index.
pub struct Editor {
    editor: DocumentEditor,
    is_encrypted: bool,
    page_count: usize,
}

impl Editor {
    /// Starts to change `document`, whose text is read with `font_system`.
    pub(crate) fn new(document: PdfDocument, font_system: Arc<FontSystem>) -> Self {
        Self {
            is_encrypted: document.origin().decryptor().is_some(),
            page_count: document.page_count(),
            editor: DocumentEditor::new(document).with_font_system(font_system),
        }
    }

    /// The objects and lines of text on the page at `index`, as edited so far.
    pub fn page_content(&mut self, index: usize) -> Result<PageContent, Error> {
        self.check_page(index)?;
        Ok(self.editor.page_content(index)?)
    }

    /// Changes the objects on the page at `index`, and returns what `edit` does. When it fails,
    /// the page stays as it was.
    pub fn edit_page<T>(
        &mut self,
        index: usize,
        edit: impl FnOnce(&mut PageContentEditor<'_>) -> WriteResult<T>,
    ) -> Result<T, Error> {
        self.check_page(index)?;
        Ok(self.editor.edit_page_content(index, edit)?)
    }

    /// Replaces `text` by `replacement` wherever it occurs within a line on the page at `index`,
    /// and returns how often it does. `fallback` draws what the font of the text cannot.
    pub fn replace_text(
        &mut self,
        index: usize,
        text: &str,
        replacement: &str,
        fallback: Option<ObjectRef<EmbeddedFont>>,
    ) -> Result<usize, Error> {
        self.check_page(index)?;
        let replaced = self
            .editor
            .replace_text(index, text, replacement, fallback)?;
        Ok(replaced)
    }

    /// Embeds a TrueType or OpenType font file for new text.
    pub fn embed_font(&mut self, file: Vec<u8>) -> Result<ObjectRef<EmbeddedFont>, Error> {
        let source = FontSource::Memory {
            data: file.into(),
            format: FontProgramFormat::TrueType,
            face_index: 0,
        };
        Ok(self.editor.assets().embed_font(source)?)
    }

    /// Adds a JPEG or JPEG 2000 file to draw on pages.
    pub fn add_image(&mut self, file: Vec<u8>) -> Result<ObjectRef<ImageXObject>, Error> {
        let image = ImageXObject::from_file(file.into())?;
        Ok(self.editor.assets().objects.add(&image)?)
    }

    /// The lower-level editor, for changes other than those of page content.
    pub fn document_editor(&mut self) -> &mut DocumentEditor {
        &mut self.editor
    }

    /// The mode that keeps an encrypted document encrypted, and otherwise the one that really
    /// removes content.
    pub fn default_save_mode(&self) -> SaveMode {
        if self.is_encrypted {
            SaveMode::Incremental
        } else {
            SaveMode::Rewritten
        }
    }

    /// Writes the document with its changes to `output`.
    pub fn save(self, mode: SaveMode, output: impl io::Write) -> Result<(), Error> {
        let entropy = &mut SystemEntropy;
        match mode {
            SaveMode::Rewritten => {
                self.editor
                    .save_rewritten(&SaveOptions::default(), entropy, output)?;
            }
            SaveMode::Incremental => self.editor.save_incremental(entropy, output)?,
        }
        Ok(())
    }

    /// Fails when there is no page at `index`.
    fn check_page(&self, index: usize) -> Result<(), Error> {
        let count = self.page_count;
        if index >= count {
            return Err(Error::PageOutOfRange { index, count });
        }
        Ok(())
    }
}

/// The random number generator of the operating system.
struct SystemEntropy;

impl EntropySource for SystemEntropy {
    fn fill(&mut self, buffer: &mut [u8]) -> Result<(), BoxedError> {
        Ok(getrandom::fill(buffer)?)
    }
}
