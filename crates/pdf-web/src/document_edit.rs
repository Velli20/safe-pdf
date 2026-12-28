//! Changes to the document that can be made again.

use std::sync::Arc;

use bytes::Bytes;
use pdf_document::document::PdfDocument;
use pdf_font::FontSource;
use pdf_graphics::{rect::Rect, transform::Transform};
use pdf_page_content::PageObjectId;
use pdf_writer::{
    ChangedPages, DocumentChange, DocumentEditor, ImageFit, ImageXObject, PageCopyReport,
    WriteError, WriteResult,
};

use crate::{content_command::WebContentCommand, page_command::PageArrangement};

/// An image and the file it was read from.
pub(crate) struct ImageFile {
    /// The file.
    pub(crate) file: Bytes,
    /// The image to embed.
    image: Box<ImageXObject>,
}

impl ImageFile {
    /// Reads a JPEG, JPEG 2000 or PNG `file`.
    ///
    /// # Errors
    /// Fails when it is none of them or cannot be embedded.
    pub(crate) fn read(file: Bytes) -> WriteResult<Self> {
        let image = ImageXObject::from_file(file.clone()).map_err(WriteError::from)?;
        Ok(Self {
            file,
            image: Box::new(image),
        })
    }
}

/// A change to the document, with pages given by the index they had then.
pub(crate) enum DocumentEdit {
    /// The objects of a page, as the host requested.
    Content {
        page: usize,
        command: WebContentCommand,
        /// Where the page was displayed then.
        page_to_device: Transform,
        /// The fonts of new text.
        fonts: Vec<FontSource>,
    },
    /// An image is drawn on a page instead of the one with the identity `object`.
    Image {
        page: usize,
        object: usize,
        image: ImageFile,
    },
    /// An image is added to a page, within `bounds` in page space.
    NewImage {
        page: usize,
        bounds: Rect,
        image: ImageFile,
    },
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
}

impl DocumentEdit {
    /// The number of pages that the change adds.
    pub(crate) fn added_page_count(&self) -> usize {
        match self {
            Self::Duplicate { .. } => 1,
            Self::Import { pages, .. } => pages.len(),
            _ => 0,
        }
    }
}

impl DocumentChange for DocumentEdit {
    /// What is not the same on copied pages.
    type Outcome = Option<PageCopyReport>;

    fn apply(&self, editor: &mut DocumentEditor) -> WriteResult<Self::Outcome> {
        match self {
            Self::Content {
                page,
                command,
                page_to_device,
                fonts,
            } => editor
                .edit_page_content(*page, |page| command.apply(page, page_to_device, fonts))?,
            Self::Image {
                page,
                object,
                image,
            } => {
                let image = editor.assets().objects.add(image.image.as_ref())?;
                editor.edit_page_content(*page, |page| {
                    page.replace_image(PageObjectId(*object), image, ImageFit::Contain)
                })?;
            }
            Self::NewImage {
                page,
                bounds,
                image,
            } => {
                let image = editor.assets().objects.add(image.image.as_ref())?;
                editor.edit_page_content(*page, |page| {
                    page.add_image(image, bounds, ImageFit::Contain)
                })?;
            }
            Self::Arrangement(arrangement) => arrangement.apply(editor)?,
            Self::Duplicate { page } => return editor.duplicate_page(*page).map(Some),
            Self::Import {
                index,
                source,
                pages,
            } => {
                let source = Arc::clone(source);
                return editor.import_pages(*index, source, pages).map(Some);
            }
        }
        Ok(None)
    }

    fn changed_pages(&self) -> ChangedPages {
        match self {
            Self::Content { page, .. } | Self::Image { page, .. } | Self::NewImage { page, .. } => {
                ChangedPages::content(*page)
            }
            Self::Arrangement(arrangement) => arrangement.changed_pages(),
            Self::Duplicate { page } => ChangedPages::moved_from(page.saturating_add(1)),
            Self::Import { index, .. } => ChangedPages::moved_from(*index),
        }
    }
}
