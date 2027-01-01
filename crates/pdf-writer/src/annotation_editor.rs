//! Changes to the annotations and fields of an existing document.

use std::collections::{BTreeMap, BTreeSet};

use pdf_annotation_core::{
    kind::AnnotationKind,
    models::{Annotation, AnnotationId, NewAnnotation},
};
use pdf_document_edit::{edited_form::EditedForm, edited_page_tree::EditedPageTree};
use pdf_font_embedding::EmbeddedFont;
use pdf_object_writer::ObjectRef;

use crate::{
    annotation_object::AnnotationObject, annotation_remover::AnnotationRemover,
    annotation_store::AnnotationStore, edited_annotation::EditedAnnotation,
    edited_annotations::EditedAnnotations, edited_document::EditedDocument, error::WriteResult,
    field_editor::FieldEditor,
};

/// What applying edited annotations could not do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppliedAnnotations {
    /// The full names that renamed fields had and that scripts of the document still use. The
    /// scripts stay as they are, so what they do with these fields no longer works.
    pub names_in_scripts: BTreeSet<String>,
}

/// Writes the difference between the annotations a document was read with and their edited
/// state.
pub(crate) struct AnnotationEditor<'a> {
    /// The annotations and fields before and after they were edited.
    edits: &'a EditedAnnotations<'a>,
    /// The font of the text in new appearances.
    font: Option<ObjectRef<EmbeddedFont>>,
    /// The objects of the annotations.
    annotations: AnnotationStore<'a>,
    /// The fields and their widgets.
    fields: FieldEditor<'a>,
}

impl<'a> AnnotationEditor<'a> {
    /// Prepares to write `edits` into `document`, which has the page tree `tree`.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read.
    pub(crate) fn new(
        document: &'a mut EditedDocument,
        tree: &'a EditedPageTree,
        font: Option<ObjectRef<EmbeddedFont>>,
        edits: &'a EditedAnnotations<'a>,
    ) -> WriteResult<Self> {
        let form = EditedForm::read(document.objects())?;
        Ok(Self {
            edits,
            font,
            annotations: AnnotationStore::new(document, tree, edits),
            fields: FieldEditor::new(edits, font, form),
        })
    }

    /// Writes all changes, and lists annotations as `orders` says, by the numbers of the pages.
    ///
    /// # Errors
    /// Fails when an object cannot be read or a changed value cannot be written.
    pub(crate) fn apply(
        mut self,
        orders: &BTreeMap<usize, Vec<AnnotationId>>,
    ) -> WriteResult<AppliedAnnotations> {
        self.fields.add_fields(&mut self.annotations)?;
        self.add_annotations()?;
        self.fields.update_fields(&mut self.annotations)?;
        self.update_annotations()?;
        AnnotationRemover {
            edits: self.edits,
            annotations: &mut self.annotations,
        }
        .remove_all()?;
        self.fields.remove_fields(&mut self.annotations)?;
        let names_in_scripts = self.fields.rename_fields(&mut self.annotations)?;
        self.fields.write(&mut self.annotations)?;
        for (page, order) in orders {
            self.annotations.reorder(*page, order)?;
        }
        self.annotations.write()?;
        Ok(AppliedAnnotations { names_in_scripts })
    }

    /// Adds the new annotations, popups last, since they refer to others.
    fn add_annotations(&mut self) -> WriteResult<()> {
        let (popups, others): (Vec<_>, Vec<_>) =
            self.edits.added_annotations().partition(|annotation| {
                matches!(annotation.content.payload, AnnotationKind::Popup { .. })
            });
        for annotation in others.into_iter().chain(popups) {
            self.add_annotation(annotation)?;
        }
        Ok(())
    }

    /// Adds the new annotation `annotation`, unless its page was removed.
    fn add_annotation(&mut self, annotation: &Annotation) -> WriteResult<()> {
        let list = self.annotations.list(annotation)?;
        if !list.has_page {
            return Ok(());
        }
        let page = list.page();
        let new = NewAnnotation {
            metadata: annotation.metadata.clone(),
            page: annotation.page,
            content: annotation.content.clone(),
        };
        let reference = match annotation.content.payload {
            AnnotationKind::Widget(binding) => {
                self.fields
                    .add_widget(&new, binding, page, &mut self.annotations)?
            }
            AnnotationKind::Popup { parent, .. } => {
                let parent = self.annotations.locate_parent(parent)?;
                let popup = AnnotationObject::popup(&new, page, parent)?;
                let reference = self.annotations.create(popup)?;
                self.annotations.link_popup(parent, Some(reference))?;
                reference
            }
            _ => {
                let assets = &mut self.annotations.document.assets;
                let object = AnnotationObject::drawn(&new, page, self.font, assets)?;
                self.annotations.create(object)?
            }
        };
        self.annotations.append(annotation, reference)
    }

    /// Writes the changes to existing annotations.
    fn update_annotations(&mut self) -> WriteResult<()> {
        for after in &self.edits.after.data.annotations {
            let Some(before) = self.edits.before.annotation(after.id) else {
                continue;
            };
            if let AnnotationKind::Widget(binding) = after.content.payload {
                self.fields
                    .update_widget(before, after, binding, &mut self.annotations)?;
            } else if before.content != after.content
                || before.metadata.flags != after.metadata.flags
            {
                self.update_annotation(before, after)?;
            }
        }
        Ok(())
    }

    /// Writes the changes to an annotation other than a widget.
    fn update_annotation(&mut self, before: &Annotation, after: &Annotation) -> WriteResult<()> {
        let annotations = &mut self.annotations;
        let list = annotations.list(after)?;
        let (page, has_page) = (list.page(), list.has_page);
        let Some(object) = annotations.locate(after)?.filter(|_| has_page) else {
            return Ok(());
        };
        let parent_before = annotations.locate_parent(before.content.payload.popup_parent())?;
        let parent_after = annotations.locate_parent(after.content.payload.popup_parent())?;
        let annotation = EditedAnnotation {
            before,
            after,
            page,
            font: self.font,
            parent_before,
            parent_after,
        };
        let changes = annotation.changes(&mut annotations.document.assets)?;
        annotations.change(object, changes)?;
        if parent_before != parent_after {
            annotations.link_popup(parent_before, None)?;
            annotations.link_popup(parent_after, Some(ObjectRef::from_id(object)))?;
        }
        Ok(())
    }
}
