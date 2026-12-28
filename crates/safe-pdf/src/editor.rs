//! Changing and saving documents.

use std::{io, sync::Arc};

use pdf_font::{FontSource, font::FontProgramFormat};
use pdf_graphics::{QuarterTurn, rect::Rect};
use pdf_object_reader::BoxedError;
use pdf_page_content::PageContent;
use pdf_text_engine::FontSystem;
use pdf_writer::{
    DocumentEditor, EmbeddedFont, EntropySource, ImageXObject, ObjectRef, PageContentEditor,
    SaveOptions, WriteError, WriteResult,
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
}

impl Editor {
    /// Starts to change `document`, whose text is read with `font_system`.
    pub(crate) fn new(document: Arc<PdfDocument>, font_system: Arc<FontSystem>) -> Self {
        Self {
            editor: DocumentEditor::new(document).with_font_system(font_system),
        }
    }

    /// The objects and lines of text on the page at `index`, as edited so far.
    pub fn page_content(&mut self, index: usize) -> Result<PageContent, Error> {
        Ok(self.editor.page_content(index)?)
    }

    /// Changes the objects on the page at `index`, and returns what `edit` does. When it fails,
    /// the page stays as it was.
    pub fn edit_page<T>(
        &mut self,
        index: usize,
        edit: impl FnOnce(&mut PageContentEditor<'_>) -> WriteResult<T>,
    ) -> Result<T, Error> {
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
        let replaced = self
            .editor
            .replace_text(index, text, replacement, fallback)?;
        Ok(replaced)
    }

    /// Moves the page at `from` so that its index becomes `to`. Links and bookmarks to it still
    /// lead to it.
    pub fn move_page(&mut self, from: usize, to: usize) -> Result<(), Error> {
        Ok(self.editor.move_page(from, to)?)
    }

    /// Turns the page at `index` clockwise by `turn` from how it is displayed now.
    pub fn rotate_page(&mut self, index: usize, turn: QuarterTurn) -> Result<(), Error> {
        Ok(self.editor.rotate_page(index, turn)?)
    }

    /// Shows only the part of the page at `index` within `bounds`, in its unrotated coordinates.
    /// The rest is hidden, not removed.
    pub fn crop_page(&mut self, index: usize, bounds: Rect) -> Result<(), Error> {
        Ok(self.editor.crop_page(index, bounds)?)
    }

    /// Removes the page at `index`. Links and bookmarks to it lead nowhere afterwards.
    pub fn remove_page(&mut self, index: usize) -> Result<(), Error> {
        Ok(self.editor.remove_page(index)?)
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
        let image = ImageXObject::from_file(file.into()).map_err(WriteError::from)?;
        let added = self.editor.assets().objects.add(&image);
        Ok(added.map_err(WriteError::from)?)
    }

    /// The lower-level editor, for changes other than those of page content.
    pub fn document_editor(&mut self) -> &mut DocumentEditor {
        &mut self.editor
    }

    /// The mode that keeps an encrypted document encrypted, and otherwise the one that really
    /// removes content.
    pub fn default_save_mode(&self) -> SaveMode {
        if self.editor.is_encrypted() {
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
}

/// The random number generator of the operating system.
struct SystemEntropy;

impl EntropySource for SystemEntropy {
    fn fill(&mut self, buffer: &mut [u8]) -> Result<(), BoxedError> {
        Ok(getrandom::fill(buffer)?)
    }
}
