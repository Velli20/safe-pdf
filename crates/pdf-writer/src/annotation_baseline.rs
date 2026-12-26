//! The annotations of an existing document before they were edited.

use num_traits::ToPrimitive;
use pdf_annotation_core::{
    AnnotationOverlay,
    engine::{Snapshot, Unsaved},
    models::{Annotation, AnnotationId, DocumentData},
};
use pdf_document::document::PdfDocument;

use crate::error::WriteResult;

/// The annotations and fields as they are read from the document.
///
/// Reading them gives them the same identities each time. Comparing an edited snapshot with
/// this tells what was changed, and what is missing from it because it was deleted rather than
/// because it could not be read.
pub(crate) struct AnnotationBaseline {
    /// The annotation layer read from the document.
    overlay: AnnotationOverlay,
    /// Its annotations and fields.
    snapshot: Snapshot<Unsaved>,
}

impl AnnotationBaseline {
    /// Reads the annotations of `document`.
    ///
    /// # Errors
    /// Fails when the document has too many pages. Annotations that cannot be read are left
    /// out.
    pub(crate) fn read(document: &PdfDocument) -> WriteResult<Self> {
        let pages = document
            .pages
            .iter()
            .map(|page| page.annotations.as_deref().unwrap_or_default());
        let form = document.interactive_form.as_ref();
        let overlay = AnnotationOverlay::new(
            pages,
            document.optional_content.as_ref(),
            form.and_then(|form| form.default_appearance.as_deref()),
        )?;
        let snapshot = overlay.snapshot();
        Ok(Self { overlay, snapshot })
    }

    /// The annotations and fields.
    pub(crate) fn data(&self) -> &DocumentData {
        self.snapshot.data()
    }

    /// The position of the annotation `id` among the readable ones of its page.
    pub(crate) fn position(&self, id: AnnotationId) -> Option<usize> {
        self.overlay.source_position(id)
    }

    /// The index of the page `annotation` is on.
    pub(crate) fn page_index(annotation: &Annotation) -> usize {
        annotation.page.0.to_usize().unwrap_or(usize::MAX)
    }
}
