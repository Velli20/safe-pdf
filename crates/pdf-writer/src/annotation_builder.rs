//! Addition of annotations to the pages of a new document.

use std::collections::BTreeMap;

use pdf_annotation_core::{
    Validate,
    kind::AnnotationKind,
    models::{AnnotationId, NewAnnotation},
    widgets::WidgetBinding,
};
use pdf_font_embedding::EmbeddedFont;
use pdf_object_reader::object_id::ObjectId;
use pdf_object_writer::ObjectRef;

use crate::{
    annotation_object::AnnotationObject,
    document_assets::DocumentAssets,
    error::{WriteError, WriteResult},
    interactive_form::InteractiveFormBuilder,
    page::Page,
};

/// Adds one annotation to a page.
pub(crate) struct AnnotationBuilder<'a> {
    /// The page.
    pub(crate) page: ObjectRef<Page>,
    /// The font of the annotation's text.
    pub(crate) font: Option<ObjectRef<EmbeddedFont>>,
    /// The form whose fields widgets display.
    pub(crate) form: &'a mut InteractiveFormBuilder,
    /// The annotations added so far.
    pub(crate) annotations: &'a mut BTreeMap<ObjectId, AnnotationObject>,
    /// The document the appearance is drawn into.
    pub(crate) assets: &'a mut DocumentAssets,
}

impl AnnotationBuilder<'_> {
    /// Draws the appearance of `annotation`, connects it with its field or parent, and adds
    /// it.
    pub(crate) fn add(
        mut self,
        annotation: &NewAnnotation,
    ) -> WriteResult<ObjectRef<AnnotationObject>> {
        annotation.content.validate()?;
        match annotation.content.payload {
            AnnotationKind::Widget(binding) => self.add_widget(annotation, binding),
            AnnotationKind::Popup {
                parent: Some(parent),
                ..
            } => self.add_popup(annotation, parent),
            _ => {
                let object =
                    AnnotationObject::drawn(annotation, self.page, self.font, self.assets)?;
                self.insert(object)
            }
        }
    }

    /// Adds a widget and lists it with the field it displays.
    fn add_widget(
        &mut self,
        annotation: &NewAnnotation,
        binding: WidgetBinding,
    ) -> WriteResult<ObjectRef<AnnotationObject>> {
        let id = binding.field();
        let field = self.form.field(id)?;
        let object = AnnotationObject::widget(
            annotation,
            binding,
            field,
            self.page,
            self.font,
            self.assets,
        )?;
        let reference = self.insert(object)?;
        let style = &annotation.content.style;
        self.form.display(id, reference, binding.option(), style)?;
        Ok(reference)
    }

    /// Adds a popup and links it from the annotation it belongs to.
    fn add_popup(
        &mut self,
        annotation: &NewAnnotation,
        parent: AnnotationId,
    ) -> WriteResult<ObjectRef<AnnotationObject>> {
        // The identity was made from a reference to the parent.
        let parent_object = ObjectId::new(parent.0, 0);
        let accepts_popup = self
            .annotations
            .get(&parent_object)
            .is_some_and(|object| object.accepts_popup_on(self.page));
        if !accepts_popup {
            return Err(WriteError::InvalidPopupParent(parent));
        }
        let popup = AnnotationObject::popup(annotation, self.page, Some(parent_object))?;
        let reference = self.insert(popup)?;
        if let Some(parent) = self.annotations.get_mut(&parent_object) {
            parent.popup = Some(reference);
        }
        Ok(reference)
    }

    /// Reserves an object for `annotation` and keeps it until the document is saved.
    fn insert(&mut self, annotation: AnnotationObject) -> WriteResult<ObjectRef<AnnotationObject>> {
        let reference = self.assets.objects.reserve()?;
        self.annotations.insert(reference.id(), annotation);
        Ok(reference)
    }
}
