//! The annotations of an existing document before they were edited.

use num_traits::ToPrimitive;
use pdf_annotation_core::{
    AnnotationOverlay, SourceAnnotation,
    engine::{Snapshot, Unsaved},
    fields::{Field, FieldId},
    models::{Annotation, AnnotationId, DocumentData},
};
use pdf_document::document::PdfDocument;

use crate::error::{WriteError, WriteResult};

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

    /// The annotation `id`, if the document had it.
    pub(crate) fn annotation(&self, id: AnnotationId) -> Option<&Annotation> {
        self.data()
            .annotations
            .iter()
            .find(|annotation| annotation.id == id)
    }

    /// The field `id`, if the document had it.
    pub(crate) fn field(&self, id: FieldId) -> Option<&Field> {
        self.data().fields.iter().find(|field| field.id == id)
    }

    /// The widgets that displayed the field `id`.
    pub(crate) fn widgets(&self, id: FieldId) -> impl Iterator<Item = &Annotation> {
        self.data()
            .annotations
            .iter()
            .filter(move |annotation| annotation.content.payload.bound_field() == Some(id))
    }

    /// The position of the annotation `id` among the readable ones of its page.
    pub(crate) fn position(&self, id: AnnotationId) -> Option<usize> {
        self.overlay.source_position(id)
    }

    /// Checks that `edited` started out as these annotations.
    ///
    /// # Errors
    /// Fails when it did not: what it lacks would be taken for deleted.
    pub(crate) fn check_origin(&self, edited: &DocumentData) -> WriteResult<()> {
        let original = self.data();
        let continues = edited.document.page_count == original.document.page_count
            && edited.next_annotation_id >= original.next_annotation_id
            && edited.next_field_id >= original.next_field_id;
        let annotations_match = edited
            .annotations
            .iter()
            .filter(|annotation| annotation.id.0 < original.next_annotation_id)
            .all(|annotation| self.is_origin_of(annotation));
        let fields_match = edited
            .fields
            .iter()
            .filter(|field| field.id.0 < original.next_field_id)
            .all(|field| {
                self.field(field.id)
                    .is_some_and(|source| source.definition.name == field.definition.name)
            });
        if continues && annotations_match && fields_match {
            Ok(())
        } else {
            Err(WriteError::ForeignSnapshot)
        }
    }

    /// Whether `edited` was read from the object that has its identity here.
    fn is_origin_of(&self, edited: &Annotation) -> bool {
        let object_number = |source: &SourceAnnotation| source.object_number;
        self.annotation(edited.id).is_some_and(|original| {
            original.page == edited.page
                && original.source().map(object_number) == edited.source().map(object_number)
        })
    }

    /// The index of the page `annotation` is on.
    pub(crate) fn page_index(annotation: &Annotation) -> usize {
        annotation.page.0.to_usize().unwrap_or(usize::MAX)
    }
}
