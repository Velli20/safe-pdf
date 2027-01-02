//! Changing and saving documents.

use std::{collections::BTreeSet, io, sync::Arc};

use pdf_annotation_core::pdf_data::AnnotationDestination;
use pdf_font::FontSource;
use pdf_graphics::{QuarterTurn, rect::Rect, transform::Transform};
use pdf_object_reader::BoxedError;
use pdf_page_content::{PageContent, PageObjectId, TextMatch, TextQuery};
use pdf_text_engine::FontSystem;
use pdf_writer::{
    AccessibilityFinding, CharacterStyle, Conformance, CopiedObjects, DocumentEditor, EmbeddedFont,
    EntropySource, FormUses, ImageXObject, NewTextFont, ObjectRef, PageContentEditor,
    PageCopyReport, RecognizedText, Redaction, RedactionReport, ReplacementReport, SaveOptions,
    SizeReduction, SizeReport, StructureEditor, WriteError, WriteResult,
};

use crate::{Document, DocumentOutline, Error, ResolvedDestination};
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

    /// Reads the bookmarks as edited so far, with the current indices of the pages they lead to.
    /// What is damaged is left out.
    pub fn outline(&mut self) -> Result<DocumentOutline, Error> {
        Ok(self.editor.outline()?)
    }

    /// Finds the place that `destination`, as a link or action states it, stands for in the
    /// document as edited so far. `None` when it has no such place, or not any more.
    pub fn resolve_destination(
        &mut self,
        destination: &AnnotationDestination,
    ) -> Result<Option<ResolvedDestination>, Error> {
        Ok(self.editor.resolve_destination(destination)?)
    }

    /// Finds what keeps people from reading the document as edited so far, by the rules of
    /// `standard`, one of those about accessibility, and what a person has to look at to tell.
    /// Finding no problems does not prove that the document meets the standard.
    pub fn check_accessibility(
        &mut self,
        standard: Conformance,
    ) -> Result<Vec<AccessibilityFinding>, Error> {
        Ok(self.editor.check_accessibility(standard)?)
    }

    /// Changes what the content of the document is and says to people who cannot see it, and the
    /// order it is read in, and returns what `edit` does. When it fails, the document stays as it
    /// was.
    pub fn edit_structure<T>(
        &mut self,
        edit: impl FnOnce(&mut StructureEditor<'_>) -> WriteResult<T>,
    ) -> Result<T, Error> {
        Ok(self.editor.edit_structure(edit)?)
    }

    /// The objects and lines of text on the page at `index`, as edited so far.
    pub fn page_content(&mut self, index: usize) -> Result<PageContent, Error> {
        Ok(self.editor.page_content(index)?)
    }

    /// Finds `query` on the page at `index`, as edited so far. Positions are in the coordinates of
    /// the unrotated page. Text that continues on another line is not found;
    /// [`PageContent::find_in_paragraphs`] finds that too.
    pub fn find_text(&mut self, index: usize, query: &TextQuery) -> Result<Vec<TextMatch>, Error> {
        Ok(self.editor.page_text(index)?.find(query))
    }

    /// Changes the objects on the page at `index` or adds text, images and drawings to it, and
    /// returns what `edit` does. When it fails, the page stays as it was.
    pub fn edit_page<T>(
        &mut self,
        index: usize,
        edit: impl FnOnce(&mut PageContentEditor<'_>) -> WriteResult<T>,
    ) -> Result<T, Error> {
        Ok(self.editor.edit_page_content(index, edit)?)
    }

    /// The objects and lines of text that a form XObject draws, as edited so far. `form` leads to it
    /// from the page at `index`: the identity of a form on the page, then of one in it, and so on.
    pub fn form_content(
        &mut self,
        index: usize,
        form: &[PageObjectId],
    ) -> Result<PageContent, Error> {
        Ok(self.editor.form_content(index, form)?)
    }

    /// Changes what a form XObject draws, in this place or wherever it is used, and returns what
    /// `edit` does. `form` leads to it as in [`Self::form_content`]; when it is empty, the page
    /// itself changes. When this fails, the document stays as it was.
    pub fn edit_form<T>(
        &mut self,
        index: usize,
        form: &[PageObjectId],
        uses: FormUses,
        edit: impl FnOnce(&mut PageContentEditor<'_>) -> WriteResult<T>,
    ) -> Result<T, Error> {
        Ok(self.editor.edit_form_content(index, form, uses, edit)?)
    }

    /// Copies the objects `ids` of the page at `index`, or of the form that `form` leads to as in
    /// [`Self::form_content`], as edited so far. The document does not change.
    pub fn copy_objects(
        &mut self,
        index: usize,
        form: &[PageObjectId],
        ids: &[PageObjectId],
    ) -> Result<CopiedObjects, Error> {
        Ok(self.editor.copy_objects(index, form, ids)?)
    }

    /// Draws `copied` above everything on the page at `index`, or in the form that `form` leads to.
    /// The objects can be from another page or document. They are where they were on their page,
    /// mapped through `matrix`. When this fails, the document stays as it was.
    pub fn paste_objects(
        &mut self,
        index: usize,
        form: &[PageObjectId],
        uses: FormUses,
        copied: &CopiedObjects,
        matrix: &Transform,
    ) -> Result<(), Error> {
        Ok(self
            .editor
            .paste_objects(index, form, uses, copied, matrix)?)
    }

    /// Replaces what `query` finds within lines of the page at `index` by `replacement`, and
    /// returns how often it does. `fallback` draws what the font of the text cannot.
    pub fn replace_text(
        &mut self,
        index: usize,
        query: &TextQuery,
        replacement: &str,
        fallback: Option<ObjectRef<EmbeddedFont>>,
    ) -> Result<usize, Error> {
        let replaced = self
            .editor
            .replace_text(index, query, replacement, fallback)?;
        Ok(replaced)
    }

    /// Replaces what `query` finds in the paragraphs of the page at `index`, also where it continues
    /// on the next line, and breaks the lines of those paragraphs again. Other paragraphs stay where
    /// they are. What cannot be replaced is returned with the reason.
    pub fn replace_text_reflowed(
        &mut self,
        index: usize,
        query: &TextQuery,
        replacement: &str,
        fallback: Option<ObjectRef<EmbeddedFont>>,
    ) -> Result<ReplacementReport, Error> {
        let replaced = self
            .editor
            .replace_text_reflowed(index, query, replacement, fallback)?;
        Ok(replaced)
    }

    /// Changes the look of what `query` finds in the paragraphs of the page at `index`, also where it
    /// continues on the next line, and breaks the lines of those paragraphs again where it takes
    /// more or less space. `fallback` draws text in another weight that no other font has. What
    /// cannot be changed is returned with the reason.
    ///
    /// [`Self::edit_page`] with [`PageContentEditor::change_paragraph`] changes one paragraph, also
    /// its alignment and line spacing.
    pub fn restyle_text_reflowed(
        &mut self,
        index: usize,
        query: &TextQuery,
        style: &CharacterStyle,
        fallback: Option<ObjectRef<EmbeddedFont>>,
    ) -> Result<ReplacementReport, Error> {
        let changed = self
            .editor
            .restyle_text_reflowed(index, query, style, fallback)?;
        Ok(changed)
    }

    /// Moves the page at `from` so that its index becomes `to`. Links and bookmarks to it still
    /// lead to it.
    pub fn move_page(&mut self, from: usize, to: usize) -> Result<(), Error> {
        Ok(self.editor.move_page(from, to)?)
    }

    /// Inserts a copy of the page at `index` after it, and returns what is not the same on it.
    /// Its form fields are fields of their own with the same values.
    pub fn duplicate_page(&mut self, index: usize) -> Result<PageCopyReport, Error> {
        Ok(self.editor.duplicate_page(index)?)
    }

    /// Inserts copies of the pages of `source` at the indices `pages`, in that order, before the
    /// page at `index`, or at the end when `index` is the page count. Returns what is not the
    /// same on them. Links, form fields, layers and bookmarks of the pages are copied too.
    pub fn import_pages(
        &mut self,
        index: usize,
        source: Document,
        pages: &[usize],
    ) -> Result<PageCopyReport, Error> {
        let source = source.into_document();
        Ok(self.editor.import_pages(index, source, pages)?)
    }

    /// Turns the page at `index` clockwise by `turn` from how it is displayed now.
    pub fn rotate_page(&mut self, index: usize, turn: QuarterTurn) -> Result<(), Error> {
        Ok(self.editor.rotate_page(index, turn)?)
    }

    /// Turns what the page at `index` draws back by `skew`, the clockwise angle in degrees by which
    /// its lines are turned as displayed. Annotations stay where they are.
    pub fn straighten_page(&mut self, index: usize, skew: f32) -> Result<(), Error> {
        Ok(self.editor.straighten_page(index, skew)?)
    }

    /// Adds `text`, which was recognized on an image of the page at `index` as it is displayed, as
    /// invisible text that can be found, selected and copied. Returns the number of words.
    pub fn add_recognized_text(
        &mut self,
        index: usize,
        text: &RecognizedText,
    ) -> Result<usize, Error> {
        Ok(self.editor.add_recognized_text(index, text)?)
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

    /// Removes the pages at all indices but `pages`, with the form fields, bookmarks, named
    /// destinations and tags that belong only to them. Metadata and attachments stay.
    pub fn retain_pages(&mut self, pages: &BTreeSet<usize>) -> Result<(), Error> {
        Ok(self.editor.retain_pages(pages)?)
    }

    /// Returns the fonts that `edit` would show new text in, without changing the document. `edit`
    /// is made to a copy. A font is also listed when it is the one the text should look like.
    pub fn preview_fonts<T>(
        &self,
        edit: impl FnOnce(&mut Self) -> Result<T, Error>,
    ) -> Result<Vec<NewTextFont>, Error> {
        self.editor.preview_fonts(|editor| {
            let mut preview = Self {
                editor: editor.clone(),
            };
            let edited = edit(&mut preview);
            *editor = preview.editor;
            edited
        })
    }

    /// Adds a font for text that the other ones cannot draw, as
    /// [`Document::add_fallback_font`] does.
    pub fn add_fallback_font(&self, file: Vec<u8>, face_index: u32) -> Result<(), Error> {
        Ok(self
            .editor
            .font_system()
            .add_fallback_font(file, face_index)?)
    }

    /// Embeds a TrueType or OpenType font file for new text.
    pub fn embed_font(&mut self, file: Vec<u8>) -> Result<ObjectRef<EmbeddedFont>, Error> {
        let source = FontSource::from_file(file.into(), 0);
        Ok(self.editor.assets().embed_font(source)?)
    }

    /// Adds a JPEG, JPEG 2000 or PNG file to draw on pages.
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
        if self.is_encrypted() {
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

    /// Whether the document was encrypted when it was opened.
    pub fn is_encrypted(&self) -> bool {
        self.editor.is_encrypted()
    }

    /// Replaces images by smaller ones and removes resources that no page uses, as
    /// [`DocumentEditor::reduce_size`] describes. Text and vector graphics stay as they are. Only
    /// [`Self::save_with_options`] and [`SaveMode::Rewritten`] write a file without what was
    /// replaced.
    pub fn reduce_size(&mut self, reduction: &SizeReduction) -> Result<SizeReport, Error> {
        Ok(self.editor.reduce_size(reduction)?)
    }

    /// Writes the document with its changes to `output` as a new file, without the content that
    /// was removed. It is encrypted only when `options` say so.
    pub fn save_with_options(
        self,
        options: &SaveOptions,
        output: impl io::Write,
    ) -> Result<(), Error> {
        let entropy = &mut SystemEntropy;
        Ok(self.editor.save_rewritten(options, entropy, output)?)
    }

    /// Writes the document with its changes to `output` as a new file, without what `redaction`
    /// asks to remove for good, and returns what was removed.
    ///
    /// The new file is read again and searched before anything is written. When something cannot
    /// be removed or checked, this fails with every reason. The file is encrypted only when
    /// `options` say so. The documentation of [`crate::writer`] describes what the new file can
    /// still tell.
    pub fn save_redacted(
        self,
        redaction: &Redaction,
        options: &SaveOptions,
        output: impl io::Write,
    ) -> Result<RedactionReport, Error> {
        let entropy = &mut SystemEntropy;
        Ok(self
            .editor
            .save_redacted(redaction, options, entropy, output)?)
    }
}

/// The random number generator of the operating system.
pub(crate) struct SystemEntropy;

impl EntropySource for SystemEntropy {
    fn fill(&mut self, buffer: &mut [u8]) -> Result<(), BoxedError> {
        Ok(getrandom::fill(buffer)?)
    }
}
