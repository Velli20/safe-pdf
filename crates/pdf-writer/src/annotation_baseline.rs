//! The annotations of an existing document before they were edited.

use std::collections::BTreeMap;

use num_traits::ToPrimitive;
use pdf_annotation_core::{
    AdoptedPages, AnnotationOverlay,
    models::{Annotation, AnnotationId, DocumentData},
};
use pdf_document::document::PdfDocument;

use crate::error::WriteResult;

/// The annotations and fields as they are read from the document and from pages added to it.
///
/// Reading them gives them the same identities each time. Comparing an edited snapshot with
/// this tells what was changed, and what is missing from it because it was deleted rather than
/// because it could not be read.
pub(crate) struct AnnotationBaseline {
    /// The annotation layer read from the document.
    overlay: AnnotationOverlay,
    /// The annotations and fields of it and of added pages.
    data: DocumentData,
    /// The positions of the annotations of added pages among the readable ones of their page.
    adopted_positions: BTreeMap<AnnotationId, usize>,
}

impl AnnotationBaseline {
    /// Reads the annotations of `document`, and adds those of the pages in `adopted`.
    ///
    /// # Errors
    /// Fails when the document has too many pages. Annotations that cannot be read are left
    /// out.
    pub(crate) fn read(document: &PdfDocument, adopted: &[AdoptedPages]) -> WriteResult<Self> {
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
        let mut data = overlay.snapshot().into_data();
        let mut adopted_positions = BTreeMap::new();
        for pages in adopted {
            let page_count = &mut data.document.page_count;
            *page_count = page_count.saturating_add(pages.count);
            data.annotations.extend(pages.annotations.iter().cloned());
            data.fields.extend(pages.fields.iter().cloned());
            adopted_positions.extend(&pages.positions);
        }
        Ok(Self {
            overlay,
            data,
            adopted_positions,
        })
    }

    /// The annotations and fields.
    pub(crate) fn data(&self) -> &DocumentData {
        &self.data
    }

    /// The position of the annotation `id` among the readable ones of its page.
    pub(crate) fn position(&self, id: AnnotationId) -> Option<usize> {
        self.overlay
            .source_position(id)
            .or_else(|| self.adopted_positions.get(&id).copied())
    }

    /// The number of the page `annotation` is on.
    pub(crate) fn page_index(annotation: &Annotation) -> usize {
        annotation.page.0.to_usize().unwrap_or(usize::MAX)
    }
}
