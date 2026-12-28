//! The form in which the changes of a session are stored.

use std::sync::Arc;

use bytes::Bytes;
use pdf_annotation_core::{NextIdentities, RecordedOperations};
use pdf_document::{document::PdfDocument, error::PdfReaderError, reader::PdfReader};
use pdf_graphics::{rect::Rect, transform::Transform};
use pdf_writer::{EditFiles, EditHistory, EditList, EditManifest, RecordedEdit};
use serde::{Deserialize, Serialize};

use crate::{
    content_command::WebContentCommand,
    document_edit::{DocumentEdit, ImageFile},
    error::{WebError, WebResult},
    new_content::NewTextFonts,
    page_command::PageArrangement,
};

/// The changes of a session. Files are given by their numbers in the [`EditFiles`].
#[derive(Serialize, Deserialize)]
pub(crate) struct SavedEdits {
    /// The fonts that the host added, in the order of their numbers.
    pub(crate) fonts: Vec<usize>,
    /// What was done in each step, including undone ones.
    pub(crate) steps: Vec<Vec<SavedEdit>>,
    /// The number of steps at the end that are undone.
    pub(crate) undone: usize,
}

impl EditManifest for SavedEdits {
    const VERSION: u32 = 1;
}

/// Something that was done in a step.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SavedEdit {
    /// The document was changed.
    Change {
        /// The change.
        change: SavedChange,
        /// The identities that annotations and fields of added pages got from then on.
        identities: Option<NextIdentities>,
    },
    /// Annotations or fields were edited.
    Annotations(RecordedOperations),
}

/// A [`DocumentEdit`] without what can be derived again.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SavedChange {
    /// The objects of a page.
    Content {
        page: usize,
        command: WebContentCommand,
        page_to_device: Transform,
    },
    /// An image instead of another.
    Image {
        page: usize,
        object: usize,
        file: usize,
    },
    /// A new image.
    NewImage {
        page: usize,
        bounds: Rect,
        file: usize,
    },
    /// The pages themselves.
    Arrangement(PageArrangement),
    /// A copy of a page.
    Duplicate { page: usize },
    /// Copies of pages of another document.
    Import {
        index: usize,
        file: usize,
        pages: Vec<usize>,
    },
}

impl SavedEdits {
    /// Describes the changes in `history` and the added `fonts`.
    pub(crate) fn list(
        history: &EditHistory<DocumentEdit>,
        fonts: &NewTextFonts,
    ) -> EditList<Self> {
        let mut files = EditFiles::default();
        let fonts = fonts.added_files().iter();
        let fonts = fonts.map(|file| files.add(file)).collect();
        let steps = history.recorded_steps().map(|step| {
            let edits = step.into_iter();
            edits.map(|edit| SavedEdit::new(edit, &mut files)).collect()
        });
        let manifest = Self {
            fonts,
            steps: steps.collect(),
            undone: history.undone_steps(),
        };
        EditList { manifest, files }
    }
}

impl SavedEdit {
    /// Describes `edit`, and adds the files it needs to `files`.
    fn new(edit: RecordedEdit<'_, DocumentEdit>, files: &mut EditFiles) -> Self {
        match edit {
            RecordedEdit::Change { change, identities } => Self::Change {
                change: SavedChange::new(change, files),
                identities,
            },
            RecordedEdit::Annotations(operations) => Self::Annotations(operations.clone()),
        }
    }
}

impl SavedChange {
    /// Describes `edit`, and adds the files it needs to `files`.
    fn new(edit: &DocumentEdit, files: &mut EditFiles) -> Self {
        match edit {
            DocumentEdit::Content {
                page,
                command,
                page_to_device,
                ..
            } => Self::Content {
                page: *page,
                command: command.clone(),
                page_to_device: *page_to_device,
            },
            DocumentEdit::Image {
                page,
                object,
                image,
            } => Self::Image {
                page: *page,
                object: *object,
                file: files.add(&image.file),
            },
            DocumentEdit::NewImage {
                page,
                bounds,
                image,
            } => Self::NewImage {
                page: *page,
                bounds: *bounds,
                file: files.add(&image.file),
            },
            DocumentEdit::Arrangement(arrangement) => Self::Arrangement(arrangement.clone()),
            DocumentEdit::Duplicate { page } => Self::Duplicate { page: *page },
            DocumentEdit::Import {
                index,
                source,
                pages,
            } => Self::Import {
                index: *index,
                file: files.add(source.origin().bytes()),
                pages: pages.clone(),
            },
        }
    }

    /// The change, with what it needs from `files` and `fonts`. `passwords` are tried on
    /// encrypted documents.
    ///
    /// # Errors
    /// Fails when a file or font is missing or cannot be read.
    pub(crate) fn into_edit(
        self,
        files: &EditFiles,
        fonts: &NewTextFonts,
        passwords: &[String],
    ) -> WebResult<DocumentEdit> {
        Ok(match self {
            Self::Content {
                page,
                command,
                page_to_device,
            } => DocumentEdit::Content {
                page,
                fonts: command.prepare(fonts)?,
                command,
                page_to_device,
            },
            Self::Image { page, object, file } => DocumentEdit::Image {
                page,
                object,
                image: ImageFile::read(files.get(file)?.clone())?,
            },
            Self::NewImage { page, bounds, file } => DocumentEdit::NewImage {
                page,
                bounds,
                image: ImageFile::read(files.get(file)?.clone())?,
            },
            Self::Arrangement(arrangement) => DocumentEdit::Arrangement(arrangement),
            Self::Duplicate { page } => DocumentEdit::Duplicate { page },
            Self::Import { index, file, pages } => DocumentEdit::Import {
                index,
                source: Arc::new(open_imported(files.get(file)?, passwords)?),
                pages,
            },
        })
    }
}

/// Reads the document in `file`, with the first of `passwords` that opens it if it needs one.
fn open_imported(file: &Bytes, passwords: &[String]) -> WebResult<PdfDocument> {
    let passwords = passwords.iter().map(|password| Some(password.as_bytes()));
    for password in std::iter::once(None).chain(passwords) {
        match PdfReader.read_from_bytes(file.clone(), password) {
            Err(PdfReaderError::IncorrectPassword) => {}
            read => return Ok(read?),
        }
    }
    Err(WebError::ImportPassword)
}
