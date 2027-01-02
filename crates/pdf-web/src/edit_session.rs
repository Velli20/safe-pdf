//! The changes made to an open document.

use std::{cell::OnceCell, collections::BTreeSet, sync::Arc};

use pdf_annotation_core::{
    ActionReceipt, ActionTrigger, AnnotationCommandRequest, AnnotationOverlay, AnnotationReceipt,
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
use pdf_font::{FontSource, Standard14Font};
use pdf_form_data::FormData;
use pdf_graphics::{Size, point::Point, rect::Rect, transform::Transform};
use pdf_optional_content::OptionalContentProperties;
use pdf_page_content::{PageContent, PageObjectId, ParagraphSpan};
use pdf_structure::DocumentStructure;
use pdf_text_engine::{FontSystem, MissingCharacters};
use pdf_writer::{
    AppliedChange, ChangedPages, DocumentChange, DocumentEditor, DocumentMetadata, EditHistory,
    EmbeddedFont, ImageFit, ImageXObject, NewTextFont, ObjectRef, PageCopyReport, PageSetup,
    RecognizedText, ReplacementReport, SaveOptions, TabOrder, WriteError, WriteResult,
};

use crate::{
    annotation_overlay::WebAnnotationOverlay,
    browser_entropy::BrowserEntropy,
    content_command::WebContentCommand,
    content_target::{EditedContent, WebContentTarget},
    copied_content::WebCopiedContent,
    copied_pages::CopiedPages,
    error::{WebError, WebResult},
    form_command::WebFormFillReport,
    new_content::NewTextFonts,
    page_command::{PageArrangement, WebPageCommand},
    page_order::PageOrder,
    page_reading::WebPageReading,
    redaction::{RedactedDocument, WebRedaction},
    text_markup_command::{CreatedMarkup, PageTextArea, WebTextMarkup},
    text_replacement::ReplacedText,
    viewport::WebViewport,
    web_audit::{
        WebAccessibilityReport, WebDocumentMetadata, WebSaveOptions, merge_metadata,
        read_effective_metadata, read_web_metadata, run_accessibility_audit,
        save_document_with_options,
    },
    web_compress::{WebCompressOptions, WebCompressedDocument, compress_document},
    web_stamps::{
        PreparedHeaderFooter, PreparedRemoveStamps, PreparedWatermark, WebHeaderFooterOptions,
        WebRemoveStampsOptions, WebStampInfo, WebWatermarkOptions, format_stamps,
    },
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
    /// The logical structure of the document as it is now, once it was read.
    structure: OnceCell<DocumentStructure>,
}

/// A change to the document, with pages given by the index they had then.
enum DocumentEdit {
    /// The objects of a page or form, as the host requested.
    Content {
        content: EditedContent,
        command: WebContentCommand,
        /// Where the page was displayed then.
        page_to_device: Transform,
        /// The fonts of new text.
        fonts: Vec<FontSource>,
    },
    /// Parts of paragraphs get the new text `text`.
    ReplaceText {
        content: EditedContent,
        spans: Vec<ParagraphSpan>,
        text: String,
    },
    /// An image is drawn instead of the one with the identity `object`.
    Image {
        content: EditedContent,
        object: usize,
        image: Box<ImageXObject>,
    },
    /// An image is added within `bounds` in page space.
    NewImage {
        content: EditedContent,
        bounds: Rect,
        image: Box<ImageXObject>,
    },
    /// Copied content is drawn, mapped to page space by `matrix`.
    Paste {
        content: EditedContent,
        copied: WebCopiedContent,
        matrix: Transform,
    },
    /// Invisible text is added to the page at the index `page`.
    RecognizedText { page: usize, text: RecognizedText },
    /// What the page at the index `page` draws is turned back by an angle.
    Straighten { page: usize, skew: f32 },
    /// The pages themselves.
    Arrangement(PageArrangement),
    /// A copy of a page follows it.
    Duplicate { page: usize },
    /// Copies of the pages of `source` at the indices `pages` are inserted before the page at
    /// `index`, or at the end.
    Import {
        index: usize,
        source: Arc<PdfDocument>,
        pages: Vec<usize>,
    },
    /// The tab key goes through the page at the index `page` in another order.
    TabOrder {
        page: usize,
        order: Option<TabOrder>,
    },
    /// The page with the number `page` lists its annotations in another order.
    AnnotationOrder {
        page: usize,
        order: Vec<AnnotationId>,
    },
    /// Draws a watermark stamp across the selected pages.
    Watermark(PreparedWatermark),
    /// Draws page headers and/or footers across the selected pages.
    HeaderFooter(PreparedHeaderFooter),
    /// Removes matching stamps from the selected pages.
    RemoveStamps(PreparedRemoveStamps),
    /// Inserts a blank page of `size` before `index`.
    InsertBlankPage { index: usize, size: Size },
    /// Replaces document metadata.
    SetMetadata(DocumentMetadata),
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
    /// The order of the pages, if it may have changed.
    pub order: Option<PageOrder>,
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
            structure: OnceCell::new(),
        })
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
        self.fonts.add(file)
    }

    /// The characters of `text` that new text cannot be drawn with: neither the bundled fonts
    /// nor the fallback fonts that may be embedded have them.
    ///
    /// # Errors
    /// Fails when a bundled font cannot be prepared, or the text is too long.
    pub fn missing_characters_in(&self, text: &str) -> WebResult<MissingCharacters> {
        self.fonts.missing_characters(text)
    }

    /// What the page `page` says now, in the order it is read.
    ///
    /// # Errors
    /// Fails when there is no such page or it cannot be read.
    pub fn page_reading(&self, page: u32) -> WebResult<WebPageReading> {
        let position = self.order.position(page)?;
        let mut editor = self.history.editor().clone();
        let structure = match self.structure.get() {
            Some(structure) => structure,
            None => {
                let structure = editor.structure()?;
                self.structure.get_or_init(|| structure)
            }
        };
        let reading = editor.page_reading(position, structure)?;
        Ok(WebPageReading::new(reading, structure))
    }

    /// The objects and lines of text that the form `target` on the page `page` draws now.
    ///
    /// # Errors
    /// Fails when there is no such page or form, or it cannot be read.
    pub fn form_content(&self, page: u32, target: &WebContentTarget) -> WebResult<PageContent> {
        let position = self.order.position(page)?;
        let mut editor = self.history.editor().clone();
        Ok(editor.form_content(position, &target.path())?)
    }

    /// Changes the content `target` on the page `page`, which `page_to_device` places in device
    /// coordinates. A command that leaves everything as it is is no step to undo.
    ///
    /// # Errors
    /// Fails without changing anything when the change is not possible.
    pub fn apply(
        &mut self,
        page: u32,
        target: &WebContentTarget,
        command: WebContentCommand,
        page_to_device: &Transform,
    ) -> WebResult<EditedPages> {
        let edit = self.content_edit(page, target, command, page_to_device)?;
        Ok(self.change_content(edit)?.edited)
    }

    /// The fonts that [`Self::apply`] would show the new text of `command` in. This changes
    /// nothing.
    ///
    /// # Errors
    /// Fails when the change is not possible.
    pub fn preview_fonts(
        &self,
        page: u32,
        target: &WebContentTarget,
        command: WebContentCommand,
        page_to_device: &Transform,
    ) -> WebResult<Vec<NewTextFont>> {
        let edit = self.content_edit(page, target, command, page_to_device)?;
        let editor = self.history.editor();
        Ok(editor.preview_fonts(|editor| edit.apply(editor))?)
    }

    /// The change that `command` makes to the content `target` on `page`.
    fn content_edit(
        &self,
        page: u32,
        target: &WebContentTarget,
        command: WebContentCommand,
        page_to_device: &Transform,
    ) -> WebResult<DocumentEdit> {
        Ok(DocumentEdit::Content {
            content: self.locate(page, target)?,
            fonts: command.prepare(&self.fonts)?,
            command,
            page_to_device: *page_to_device,
        })
    }

    /// Replaces the characters of each of `spans` in the content `target` on `page` by `text`, and
    /// breaks the lines of the paragraphs they are in again. Those that cannot be replaced stay as
    /// they are. When none changes, this is no step to undo.
    ///
    /// # Errors
    /// Fails without changing anything when there is no such page or form, or it cannot be
    /// read or written.
    pub fn replace_text(
        &mut self,
        page: u32,
        target: &WebContentTarget,
        spans: Vec<ParagraphSpan>,
        text: String,
    ) -> WebResult<ReplacedText> {
        let edit = DocumentEdit::ReplaceText {
            content: self.locate(page, target)?,
            spans,
            text,
        };
        let ChangedContent { edited, outcome } = self.change_content(edit)?;
        let report = match outcome {
            EditOutcome::Replaced { report, .. } => report,
            EditOutcome::Unchanged
            | EditOutcome::Changed
            | EditOutcome::Copied(_)
            | EditOutcome::RemovedStamps(_) => ReplacementReport::default(),
        };
        Ok(ReplacedText { edited, report })
    }

    /// The fonts that [`Self::replace_text`] would show `text` in, for each of the `spans` that it
    /// can replace. This changes nothing.
    ///
    /// # Errors
    /// As [`Self::replace_text`].
    pub fn preview_replacement_fonts(
        &self,
        page: u32,
        target: &WebContentTarget,
        spans: Vec<ParagraphSpan>,
        text: String,
    ) -> WebResult<Vec<NewTextFont>> {
        let edit = DocumentEdit::ReplaceText {
            content: self.locate(page, target)?,
            spans,
            text,
        };
        let editor = self.history.editor();
        Ok(editor.preview_fonts(|editor| edit.apply(editor))?)
    }

    /// Draws the JPEG, JPEG 2000 or PNG `file` in the place of the image `object` in the content
    /// `target` on `page`.
    ///
    /// # Errors
    /// Fails without changing anything when that is not possible.
    pub fn replace_image(
        &mut self,
        page: u32,
        target: &WebContentTarget,
        object: usize,
        file: Vec<u8>,
    ) -> WebResult<EditedPages> {
        let image = Box::new(ImageXObject::from_file(file.into()).map_err(WriteError::from)?);
        let edit = DocumentEdit::Image {
            content: self.locate(page, target)?,
            object,
            image,
        };
        Ok(self.change_content(edit)?.edited)
    }

    /// Adds the JPEG, JPEG 2000 or PNG `file` above the content `target` on `page`, which
    /// `page_to_device` places in device coordinates. The image keeps its proportions in the
    /// middle of the rectangle with the left, top, right and bottom edges `bounds`, and is upright
    /// when the page is displayed.
    ///
    /// # Errors
    /// Fails without changing anything when that is not possible.
    pub fn add_image(
        &mut self,
        page: u32,
        target: &WebContentTarget,
        file: Vec<u8>,
        bounds: [f32; 4],
        page_to_device: &Transform,
    ) -> WebResult<EditedPages> {
        let image = Box::new(ImageXObject::from_file(file.into()).map_err(WriteError::from)?);
        let edit = DocumentEdit::NewImage {
            content: self.locate(page, target)?,
            bounds: page_to_device.inverse_map_rect(&Rect::from(bounds))?,
            image,
        };
        Ok(self.change_content(edit)?.edited)
    }

    /// Copies the objects `objects` of the content `target` on `page`, which `page_to_device`
    /// places in device coordinates. This changes nothing.
    ///
    /// # Errors
    /// Fails when there are no such objects, or one of them cannot be copied.
    pub fn copy_content(
        &self,
        page: u32,
        target: &WebContentTarget,
        objects: &[PageObjectId],
        page_to_device: &Transform,
    ) -> WebResult<WebCopiedContent> {
        if objects.is_empty() {
            return Err(WebError::InvalidInput("no objects"));
        }
        let position = self.order.position(page)?;
        let mut editor = self.history.editor().clone();
        let copied = editor.copy_objects(position, &target.path(), objects)?;
        Ok(WebCopiedContent::new(copied, *page_to_device))
    }

    /// Draws `copied`, which can be from another document, above the content `target` on `page`.
    /// `page_to_device` places that page in device coordinates, in which the content is `offset`
    /// away from where it was on its own page.
    ///
    /// # Errors
    /// Fails without changing anything when that is not possible.
    pub fn paste_content(
        &mut self,
        overlay: &mut WebAnnotationOverlay,
        page: u32,
        target: &WebContentTarget,
        copied: &WebCopiedContent,
        offset: Point,
        page_to_device: &Transform,
    ) -> WebResult<EditedPages> {
        let edit = DocumentEdit::Paste {
            content: self.locate(page, target)?,
            copied: copied.clone(),
            matrix: copied.placement(offset, page_to_device)?,
        };
        let pages = self.change_content(edit)?.edited;
        self.follow(&pages, overlay);
        Ok(pages)
    }

    /// Finds the content `target` on the page `page`.
    fn locate(&self, page: u32, target: &WebContentTarget) -> WebResult<EditedContent> {
        let position = self.order.position(page)?;
        Ok(target.locate(self.history.editor(), position)?)
    }

    /// Makes `edit`, which changes what pages draw but not their order, and reads those pages.
    fn change_content(&mut self, edit: DocumentEdit) -> WebResult<ChangedContent> {
        let (order, edited) = (&self.order, &self.edited);
        let changed = self.history.apply(edit, |applied| {
            let edited = EditedPages::read(applied.editor, applied.pages, order, edited)?;
            WebResult::Ok(ChangedContent {
                edited,
                outcome: applied.outcome,
            })
        })?;
        self.structure.take();
        let pages = changed.edited.content.iter();
        self.edited.extend(pages.map(|page| page.number));
        Ok(changed)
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
        let edit = DocumentEdit::Arrangement(arrangement);
        let (order, edited) = (&self.order, &self.edited);
        let pages = self.history.apply(edit, |applied| {
            EditedPages::read(applied.editor, applied.pages, order, edited)
        })?;
        self.structure.take();
        self.edited.extend(command.redrawn_pages());
        self.follow(&pages, overlay);
        Ok(pages)
    }

    /// Adds `text`, which was recognized on an image of the page `page` as it is displayed, as
    /// invisible text. Without words this is no step to undo.
    ///
    /// # Errors
    /// Fails without changing anything when there is no such page, it cannot be read, or a position
    /// or the size of the image is not usable.
    pub fn add_recognized_text(
        &mut self,
        page: u32,
        text: RecognizedText,
    ) -> WebResult<EditedPages> {
        let page = self.order.position(page)?;
        let edit = DocumentEdit::RecognizedText { page, text };
        Ok(self.change_content(edit)?.edited)
    }

    /// Turns what the page `page` draws back by the clockwise angle `skew` in degrees.
    ///
    /// # Errors
    /// Fails without changing anything when there is no such page, it cannot be read, or the angle
    /// is 45 degrees or more.
    pub fn straighten_page(&mut self, page: u32, skew: f32) -> WebResult<EditedPages> {
        let page = self.order.position(page)?;
        let edit = DocumentEdit::Straighten { page, skew };
        Ok(self.change_content(edit)?.edited)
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
        self.add_pages(overlay, edit, 1, |annotations, sources| {
            let copy = sources.first().copied().unwrap_or_default();
            Ok(annotations.adopt_copy(copy, page)?)
        })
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
        let count = pages.len();
        let edit = DocumentEdit::Import {
            index,
            source,
            pages,
        };
        self.add_pages(overlay, edit, count, |annotations, sources| {
            Ok(annotations.adopt_pages(sources.iter().copied())?)
        })
    }

    /// Makes `edit`, which adds `count` pages. `adopt` adds their annotations, given in the
    /// order of the pages, to the annotations, and returns the number it gave the first page.
    fn add_pages(
        &mut self,
        overlay: &mut WebAnnotationOverlay,
        edit: DocumentEdit,
        count: usize,
        adopt: impl FnOnce(&mut AnnotationOverlay, &[&[SourceAnnotation]]) -> WebResult<u32>,
    ) -> WebResult<AddedPages> {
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
                if sources.len() != count
                    || !numbers.clone().eq(added.clone())
                    || adopt(annotations, &sources)? != first
                {
                    return Err(WebError::InvalidInput("page numbers"));
                }
                let report = match outcome {
                    EditOutcome::Copied(report) => report,
                    EditOutcome::Unchanged
                    | EditOutcome::Changed
                    | EditOutcome::Replaced { .. }
                    | EditOutcome::RemovedStamps(_) => PageCopyReport::default(),
                };
                let copies = CopiedPages::new(numbers.collect(), report);
                Ok(AddedPages { edited, copies })
            },
        )?;
        self.structure.take();
        self.follow(&pages.edited, overlay);
        Ok(pages)
    }

    /// Takes over the pages, and their layers in `overlay`, after a step.
    fn follow(&mut self, pages: &EditedPages, overlay: &mut WebAnnotationOverlay) {
        if let Some(order) = &pages.order {
            self.order = order.clone();
        }
        overlay.core_mut().redeclare_optional_content(&pages.layers);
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

    /// Fills `data` into the fields of `overlay`, as one step to undo. Values that the form does
    /// not accept are only reported.
    ///
    /// # Errors
    /// Fails without changing anything when the fields cannot be calculated.
    pub fn fill_form(
        &mut self,
        overlay: &mut WebAnnotationOverlay,
        data: &FormData,
    ) -> WebResult<WebFormFillReport> {
        let mut report = self
            .history
            .edit_annotations(overlay.core_mut(), |annotations| {
                let report = data.fill(annotations)?;
                WebResult::Ok(WebFormFillReport::new(report, annotations))
            })?;
        report.pages.retain(|page| self.order.contains(*page));
        Ok(report)
    }

    /// The order in which the tab key goes through the page `page`, if it states one.
    ///
    /// # Errors
    /// Fails when there is no such page or it cannot be read.
    pub fn tab_order(&self, page: u32) -> WebResult<Option<TabOrder>> {
        let position = self.order.position(page)?;
        Ok(self.history.editor().clone().page_tab_order(position)?)
    }

    /// Sets the order in which the tab key goes through the page `page`, or leaves it to the
    /// viewer.
    ///
    /// # Errors
    /// Fails without changing anything when there is no such page or it cannot be read.
    pub fn set_tab_order(&mut self, page: u32, order: Option<TabOrder>) -> WebResult<()> {
        let page = self.order.position(page)?;
        self.change_content(DocumentEdit::TabOrder { page, order })?;
        Ok(())
    }

    /// The order in which the page `page` lists the annotations of `overlay`.
    ///
    /// # Errors
    /// Fails when there is no such page or the document cannot be read.
    pub fn annotation_order(
        &self,
        overlay: &WebAnnotationOverlay,
        page: u32,
    ) -> WebResult<Vec<AnnotationId>> {
        self.order.position(page)?;
        let number = usize::try_from(page).map_err(WriteError::from)?;
        let editor = self.history.editor();
        Ok(editor.annotation_order(number, &overlay.snapshot())?)
    }

    /// Makes the page `page` list its annotations in the order `order`. The ones that are not in
    /// it keep their places.
    ///
    /// # Errors
    /// Fails without changing anything when there is no such page.
    pub fn set_annotation_order(&mut self, page: u32, order: Vec<AnnotationId>) -> WebResult<()> {
        self.order.position(page)?;
        let page = usize::try_from(page).map_err(WriteError::from)?;
        self.change_content(DocumentEdit::AnnotationOrder { page, order })?;
        Ok(())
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
        self.structure.take();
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
        self.structure.take();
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
        let FinishedEdits {
            editor,
            names_in_scripts,
        } = self.finished_edits(overlay)?;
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
            names_in_scripts,
        })
    }

    /// Writes the document with its changes and the annotations and field values of `overlay` as a
    /// new file, without what `redaction` asks to remove for good. The open document stays as it
    /// is.
    ///
    /// # Errors
    /// Fails with every reason when something cannot be removed or checked, or needs a decision.
    pub fn save_redacted(
        &self,
        redaction: &WebRedaction,
        overlay: &WebAnnotationOverlay,
    ) -> WebResult<RedactedDocument> {
        let editor = self.finished_edits(overlay)?.editor;
        let options = redaction.save_options();
        let redaction = redaction.to_redaction(&self.order)?;
        let mut file = Vec::new();
        let report = editor.save_redacted(&redaction, &options, &mut BrowserEntropy, &mut file)?;
        Ok(RedactedDocument { file, report })
    }

    /// Writes the document as it was opened, followed by its changes, so that signatures stay
    /// intact unless a change breaks them.
    ///
    /// # Errors
    /// Fails when a changed annotation or field cannot be written.
    pub fn save_incremental(&self, overlay: &WebAnnotationOverlay) -> WebResult<SavedDocument> {
        let FinishedEdits {
            editor,
            names_in_scripts,
        } = self.finished_edits(overlay)?;
        let mut file = Vec::new();
        editor.save_incremental(&mut BrowserEntropy, &mut file)?;
        Ok(SavedDocument {
            file,
            keeps_removed_content: true,
            names_in_scripts,
        })
    }

    /// Compresses the document with all changes and writes it as a new file.
    ///
    /// # Errors
    /// Fails when annotations cannot be applied, size reduction fails, or writing fails.
    pub fn save_compressed(
        &self,
        overlay: &WebAnnotationOverlay,
        options: &WebCompressOptions,
    ) -> WebResult<WebCompressedDocument> {
        let FinishedEdits { editor, .. } = self.finished_edits(overlay)?;
        let original_bytes = self.opened_document().origin().bytes().len();
        compress_document(editor, original_bytes, options, &mut BrowserEntropy)
    }

    /// Saves the document with custom encryption, permissions, and compression options.
    ///
    /// # Errors
    /// Fails when annotations cannot be applied, encryption settings are invalid, or writing fails.
    pub fn save_with_options(
        &self,
        overlay: &WebAnnotationOverlay,
        options: &WebSaveOptions,
    ) -> WebResult<SavedDocument> {
        let FinishedEdits {
            editor,
            names_in_scripts,
        } = self.finished_edits(overlay)?;
        save_document_with_options(editor, names_in_scripts, options, &mut BrowserEntropy)
    }

    /// Adds a text watermark across the selected pages as an undoable edit.
    ///
    /// # Errors
    /// Fails without changing anything when options are invalid or drawing fails.
    pub fn add_watermark(&mut self, options_json: &str) -> WebResult<EditedPages> {
        let prepared = WebWatermarkOptions::prepare(options_json, self.order.numbers().len())?;
        Ok(self
            .change_content(DocumentEdit::Watermark(prepared))?
            .edited)
    }

    /// Adds page headers and/or footers across the selected pages as an undoable edit.
    ///
    /// # Errors
    /// Fails without changing anything when options are invalid or bands do not fit.
    pub fn add_header_footer(&mut self, options_json: &str) -> WebResult<EditedPages> {
        let prepared = WebHeaderFooterOptions::prepare(options_json, self.order.numbers().len())?;
        Ok(self
            .change_content(DocumentEdit::HeaderFooter(prepared))?
            .edited)
    }

    /// Lists all marked stamps (headers, footers, watermarks) on the 0-based page `index`.
    ///
    /// # Errors
    /// Fails when `index` is out of range or page content cannot be read.
    pub fn stamps(&self, index: usize) -> WebResult<Vec<WebStampInfo>> {
        if index >= self.order.numbers().len() {
            return Err(WebError::InvalidInput("page index out of range"));
        }
        let mut editor = self.history.editor().clone();
        Ok(format_stamps(index, editor.stamps(index)?))
    }

    /// Removes matching stamps from the selected pages as an undoable edit and returns the count.
    ///
    /// # Errors
    /// Fails without changing anything when options are invalid or page content cannot be read.
    pub fn remove_stamps(&mut self, options_json: &str) -> WebResult<(EditedPages, usize)> {
        let prepared = WebRemoveStampsOptions::prepare(options_json, self.order.numbers().len())?;
        let ChangedContent { edited, outcome } =
            self.change_content(DocumentEdit::RemoveStamps(prepared))?;
        let removed = match outcome {
            EditOutcome::RemovedStamps(count) => count,
            _ => 0,
        };
        Ok((edited, removed))
    }

    /// Inserts a blank page of `size` before 0-based `index` as an undoable edit.
    ///
    /// # Errors
    /// Fails without changing anything when `index` is past the end or `size` is invalid.
    pub fn insert_blank_page(
        &mut self,
        overlay: &mut WebAnnotationOverlay,
        index: usize,
        size: Size,
    ) -> WebResult<(EditedPages, u32)> {
        if !size.validate() {
            return Err(WebError::InvalidInput(
                "page size must be positive and finite",
            ));
        }
        let edit = DocumentEdit::InsertBlankPage { index, size };
        let AddedPages { edited, copies } =
            self.add_pages(overlay, edit, 1, |annotations, sources| {
                Ok(annotations.adopt_pages(sources.iter().copied())?)
            })?;
        let number = copies
            .pages
            .first()
            .copied()
            .ok_or(WebError::InvalidInput("missing inserted page number"))?;
        Ok((edited, number))
    }

    /// Audits accessibility of the document (with all pending edits) against `conformance`.
    ///
    /// # Errors
    /// Fails when `conformance` is unknown or the document cannot be audited.
    pub fn check_accessibility(
        &self,
        overlay: &WebAnnotationOverlay,
        conformance: Option<&str>,
    ) -> WebResult<WebAccessibilityReport> {
        let FinishedEdits { editor, .. } = self.finished_edits(overlay)?;
        run_accessibility_audit(editor, conformance)
    }

    /// Reads the document's current metadata for JavaScript callers.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read.
    pub fn web_metadata(&self) -> WebResult<WebDocumentMetadata> {
        read_web_metadata(self.history.editor())
    }

    /// Reads the raw [`DocumentMetadata`] of the document as edited so far.
    pub(crate) fn raw_metadata(&self) -> Option<DocumentMetadata> {
        read_effective_metadata(self.history.editor()).ok()
    }

    /// Updates metadata fields from JSON as an undoable edit.
    ///
    /// # Errors
    /// Fails when the JSON is malformed or metadata cannot be written.
    pub fn set_metadata(&mut self, json: &str) -> WebResult<()> {
        let patch: WebDocumentMetadata = serde_json::from_str(json)?;
        let current = read_effective_metadata(self.history.editor())?;
        let updated = merge_metadata(current, &patch);
        self.change_content(DocumentEdit::SetMetadata(updated))?;
        Ok(())
    }

    /// The document as it was opened, without the changes.
    pub(crate) fn opened_document(&self) -> &PdfDocument {
        self.history.editor().document()
    }

    /// A copy of the document with all changes, including those of `overlay`.
    ///
    /// # Errors
    /// Fails when a changed annotation or field cannot be written.
    pub(crate) fn finished_edits(
        &self,
        overlay: &WebAnnotationOverlay,
    ) -> WebResult<FinishedEdits> {
        let mut editor = self.history.editor().clone();
        let mut names_in_scripts = BTreeSet::new();
        if self.history.has_annotation_changes() || editor.has_annotation_orders() {
            let font = self.annotation_font(&mut editor)?;
            let applied = editor.apply_annotations(&overlay.snapshot(), font)?;
            names_in_scripts = applied.names_in_scripts;
        }
        Ok(FinishedEdits {
            editor,
            names_in_scripts,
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

/// The document with all changes, ready to be saved or signed.
pub(crate) struct FinishedEdits {
    /// The changed document.
    pub editor: DocumentEditor,
    /// The names that renamed fields had and that scripts still use.
    pub names_in_scripts: BTreeSet<String>,
}

/// A document written to memory.
pub struct SavedDocument {
    /// The file.
    pub file: Vec<u8>,
    /// Whether removed content can be recovered from it, as from the update of an encrypted
    /// file.
    pub keeps_removed_content: bool,
    /// The names that renamed fields had and that scripts still use.
    pub names_in_scripts: BTreeSet<String>,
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
            layers: editor.optional_content()?.unwrap_or_default(),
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

/// The pages after a change to what they draw.
struct ChangedContent {
    /// The pages that the step affected.
    edited: EditedPages,
    /// What the change did.
    outcome: EditOutcome,
}

/// What a [`DocumentEdit`] did.
enum EditOutcome {
    /// Everything is as it was.
    Unchanged,
    /// The document changed.
    Changed,
    /// Text was to be replaced.
    Replaced {
        /// What was replaced, and what was not.
        report: ReplacementReport,
        /// Whether that changed anything.
        has_changes: bool,
    },
    /// Pages were copied, with what is not the same on the copies.
    Copied(PageCopyReport),
    /// Stamps were removed from one or more pages.
    RemovedStamps(usize),
}

impl DocumentChange for DocumentEdit {
    type Outcome = EditOutcome;

    fn apply(&self, editor: &mut DocumentEditor) -> WriteResult<Self::Outcome> {
        match self {
            Self::Content {
                content,
                command,
                page_to_device,
                fonts,
            } => {
                let has_changes = content.edit(editor, |page| {
                    command.apply(page, page_to_device, fonts)?;
                    Ok(page.has_changes())
                })?;
                if !has_changes {
                    return Ok(EditOutcome::Unchanged);
                }
            }
            Self::ReplaceText {
                content,
                spans,
                text,
            } => {
                return content.edit(editor, |page| {
                    Ok(EditOutcome::Replaced {
                        report: page.replace_text_reflowed(spans, text, None),
                        has_changes: page.has_changes(),
                    })
                });
            }
            Self::Image {
                content,
                object,
                image,
            } => {
                let image = editor.assets().objects.add(image.as_ref())?;
                content.edit(editor, |page| {
                    page.replace_image(PageObjectId(*object), image, ImageFit::Contain)
                })?;
            }
            Self::NewImage {
                content,
                bounds,
                image,
            } => {
                let image = editor.assets().objects.add(image.as_ref())?;
                content.edit(editor, |page| {
                    page.add_image(image, bounds, ImageFit::Contain)
                })?;
            }
            Self::Paste {
                content,
                copied,
                matrix,
            } => content.paste(editor, copied.objects(), matrix)?,
            Self::RecognizedText { page, text } => {
                if editor.add_recognized_text(*page, text)? == 0 {
                    return Ok(EditOutcome::Unchanged);
                }
            }
            Self::Straighten { page, skew } => editor.straighten_page(*page, *skew)?,
            Self::Arrangement(arrangement) => arrangement.apply(editor)?,
            Self::Duplicate { page } => {
                return editor.duplicate_page(*page).map(EditOutcome::Copied);
            }
            Self::Import {
                index,
                source,
                pages,
            } => {
                let source = Arc::clone(source);
                let report = editor.import_pages(*index, source, pages)?;
                return Ok(EditOutcome::Copied(report));
            }
            Self::TabOrder { page, order } => editor.set_page_tab_order(*page, *order)?,
            Self::AnnotationOrder { page, order } => {
                editor.set_annotation_order(*page, order.clone())?;
            }
            Self::Watermark(watermark) => {
                watermark.apply(editor)?;
            }
            Self::HeaderFooter(bands) => {
                bands.apply(editor)?;
            }
            Self::RemoveStamps(removal) => {
                return removal.apply(editor).map(EditOutcome::RemovedStamps);
            }
            Self::InsertBlankPage { index, size } => {
                editor.insert_page(*index, PageSetup::new(*size), |_| Ok(()))?;
            }
            Self::SetMetadata(metadata) => {
                editor.set_metadata(metadata)?;
            }
        }
        Ok(EditOutcome::Changed)
    }

    fn has_effect(outcome: &Self::Outcome) -> bool {
        match outcome {
            EditOutcome::Unchanged => false,
            EditOutcome::Replaced { has_changes, .. } => *has_changes,
            EditOutcome::RemovedStamps(count) => *count > 0,
            EditOutcome::Changed | EditOutcome::Copied(_) => true,
        }
    }

    fn changed_pages(&self) -> ChangedPages {
        match self {
            Self::Content { content, .. }
            | Self::ReplaceText { content, .. }
            | Self::Image { content, .. }
            | Self::NewImage { content, .. }
            | Self::Paste { content, .. } => content.changed_pages(),
            Self::RecognizedText { page, .. } | Self::Straighten { page, .. } => {
                ChangedPages::content(*page)
            }
            Self::Arrangement(arrangement) => arrangement.changed_pages(),
            Self::Duplicate { page } => ChangedPages::moved_from(page.saturating_add(1)),
            Self::Import { index, .. } | Self::InsertBlankPage { index, .. } => {
                ChangedPages::moved_from(*index)
            }
            Self::Watermark(watermark) => ChangedPages::contents(watermark.pages.clone()),
            Self::HeaderFooter(bands) => ChangedPages::contents(bands.pages.clone()),
            Self::RemoveStamps(removal) => ChangedPages::contents(removal.pages.clone()),
            // Nothing is drawn in another way before the document is saved.
            Self::TabOrder { .. } | Self::AnnotationOrder { .. } | Self::SetMetadata(_) => {
                ChangedPages::default()
            }
        }
    }
}
