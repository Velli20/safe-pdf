//! Edits of a page repeated on a copy of it.

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    commands::{AnnotationCommand, Operation},
    events::Change,
    fields::{Field, FieldId, FieldKind, NewField, OptionId},
    import::{ImportedDocument, SourcePlace},
    kind::AnnotationKind,
    layer_error::{AnnotationLayerError, AnnotationLayerResult},
    metadata::FieldMetadata,
    models::{Annotation, AnnotationId, NewAnnotation, PageIndex},
    widgets::WidgetBinding,
};

/// An option of a field and the same one of the copied field.
struct CopiedOption {
    /// The option on the original page.
    original: WidgetBinding,
    /// The option on the copy.
    copy: OptionId,
}

/// A copy of a page, whose annotations are as those of the original were read.
pub(crate) struct CopiedPage<'a> {
    document: &'a mut ImportedDocument,
    /// The number of the original.
    original: u32,
    /// The number of the copy.
    number: u32,
    /// The copies of annotations, by the identity of the original.
    annotations: BTreeMap<AnnotationId, AnnotationId>,
    /// The copies of fields that were read from the document. They have only the options that
    /// the page shows.
    fields: BTreeMap<FieldId, FieldId>,
    /// The options of `fields`.
    options: Vec<CopiedOption>,
    /// The copies made here of whole fields.
    cloned_fields: BTreeMap<FieldId, FieldId>,
}

impl<'a> CopiedPage<'a> {
    /// Prepares to edit the page `number`, a copy of the page `original`.
    pub(crate) fn new(document: &'a mut ImportedDocument, original: u32, number: u32) -> Self {
        Self {
            document,
            original,
            number,
            annotations: BTreeMap::new(),
            fields: BTreeMap::new(),
            options: Vec::new(),
            cloned_fields: BTreeMap::new(),
        }
    }

    /// Makes the copy look as the original does now.
    ///
    /// # Errors
    /// Fails halfway when no identities or revisions are left.
    pub(crate) fn edit_like_original(mut self) -> AnnotationLayerResult<()> {
        let discarded = self.pair_annotations();
        self.document.engine.discard(&discarded);
        self.copy_edits();
        self.copy_values();
        self.copy_created()
    }

    /// Finds the copies of the annotations, and returns those whose original was deleted.
    fn pair_annotations(&mut self) -> BTreeSet<AnnotationId> {
        let mut discarded = BTreeSet::new();
        for copy in self.annotations_on(self.number) {
            let place = self.document.places.get(&copy.id);
            let original = place.and_then(|place| {
                self.document.annotation_at(SourcePlace {
                    page: self.original,
                    ..*place
                })
            });
            // One that could only be read on the copy has nothing to follow.
            let Some(original) = original else {
                continue;
            };
            let Some(original) = self.annotation(original) else {
                discarded.insert(copy.id);
                continue;
            };
            let (id, binding) = (original.id, original.content.payload.binding());
            self.annotations.insert(id, copy.id);
            if let (Some(original), Some(copy)) = (binding, copy.content.payload.binding()) {
                self.fields.insert(original.field(), copy.field());
                let option = copy.option();
                self.options
                    .extend(option.map(|copy| CopiedOption { original, copy }));
            }
        }
        discarded
    }

    /// Repeats the edits of annotations that were read from the document.
    fn copy_edits(&mut self) {
        for (original, copy) in &self.annotations {
            let Some(original) = self.annotation(*original).cloned() else {
                continue;
            };
            let parent = original.content.payload.popup_parent();
            let parent = parent.and_then(|parent| self.annotations.get(&parent).copied());
            self.document.engine.revise_annotation(*copy, |copy| {
                copy.metadata.flags = original.metadata.flags;
                // What was not edited can refer to the original page or its fields.
                if !original.content_edited {
                    return;
                }
                let mut content = original.content;
                match &mut content.payload {
                    AnnotationKind::Widget(_) => content.payload = copy.content.payload.clone(),
                    AnnotationKind::Popup { parent: linked, .. } => *linked = parent,
                    _ => {}
                }
                copy.set_content(content);
            });
        }
    }

    /// Gives the copied fields the values of the originals.
    fn copy_values(&mut self) {
        for (original, copy) in &self.fields {
            let Some(original) = self.field(*original).cloned() else {
                continue;
            };
            let option = |selected: Option<OptionId>| {
                let selected = selected?;
                let mut options = self.options.iter();
                let option = options.find(|option| {
                    option.original.field() == original.id
                        && option.original.option() == Some(selected)
                })?;
                Some(option.copy)
            };
            let revise = |copy: &mut FieldKind| match (original.definition.content, copy) {
                (FieldKind::Text(original), FieldKind::Text(copy)) => copy.value = original.value,
                (FieldKind::Checkbox(original), FieldKind::Checkbox(copy)) => {
                    copy.checked = original.checked;
                }
                (FieldKind::CheckboxGroup(original), FieldKind::CheckboxGroup(copy)) => {
                    copy.selected = option(original.selected);
                }
                (FieldKind::Radio(original), FieldKind::Radio(copy)) => {
                    copy.selected = option(original.selected);
                }
                (FieldKind::ListBox(original), FieldKind::ListBox(copy)) => {
                    copy.selection = original.selection;
                }
                (FieldKind::ComboBox(original), FieldKind::ComboBox(copy)) => {
                    copy.value = original.value;
                }
                _ => {}
            };
            self.document.engine.revise_field(*copy, revise);
        }
    }

    /// Copies the annotations that were created on the original, popups last, since they refer
    /// to others.
    fn copy_created(&mut self) -> AnnotationLayerResult<()> {
        let mut created = self.annotations_on(self.original);
        created.retain(|annotation| !self.document.places.contains_key(&annotation.id));
        created.sort_by_key(|annotation| {
            matches!(annotation.content.payload, AnnotationKind::Popup { .. })
        });
        for annotation in created {
            let Annotation {
                metadata,
                id,
                mut content,
                ..
            } = annotation;
            match &mut content.payload {
                AnnotationKind::Widget(binding) => *binding = self.copy_binding(*binding)?,
                AnnotationKind::Popup { parent, .. } => {
                    *parent = parent.and_then(|parent| self.annotations.get(&parent).copied());
                }
                _ => {}
            }
            let copy = NewAnnotation {
                metadata,
                page: PageIndex(self.number),
                content,
            };
            let Change::Created(copy) = self.dispatch(Operation::Create { annotation: copy })?
            else {
                return Err(AnnotationLayerError::UnexpectedChange);
            };
            self.annotations.insert(id, copy);
        }
        Ok(())
    }

    /// The binding to the copy of what `binding` displays. A field that has no copy with the
    /// same option is copied as a whole.
    fn copy_binding(&mut self, binding: WidgetBinding) -> AnnotationLayerResult<WidgetBinding> {
        let known = self.fields.get(&binding.field()).copied();
        if let Some(field) = known {
            let mut options = self.options.iter();
            let option = options.find(|option| option.original == binding);
            match (binding, option.map(|option| option.copy)) {
                (WidgetBinding::Field { .. }, _) => return Ok(WidgetBinding::Field { field }),
                (WidgetBinding::RadioOption { .. }, Some(option)) => {
                    return Ok(WidgetBinding::RadioOption { field, option });
                }
                (WidgetBinding::CheckboxOption { .. }, Some(option)) => {
                    return Ok(WidgetBinding::CheckboxOption { field, option });
                }
                _ => {}
            }
        }
        let field = self.clone_field(binding.field())?;
        Ok(match binding {
            WidgetBinding::Field { .. } => WidgetBinding::Field { field },
            WidgetBinding::RadioOption { option, .. } => {
                WidgetBinding::RadioOption { field, option }
            }
            WidgetBinding::CheckboxOption { option, .. } => {
                WidgetBinding::CheckboxOption { field, option }
            }
        })
    }

    /// The copy of the whole field `original`, made on first use.
    fn clone_field(&mut self, original: FieldId) -> AnnotationLayerResult<FieldId> {
        if let Some(known) = self.cloned_fields.get(&original) {
            return Ok(*known);
        }
        let field = self
            .field(original)
            .ok_or(AnnotationLayerError::InvalidInput("field of a widget"))?;
        let copy = NewField {
            metadata: FieldMetadata::default(),
            name: self.free_name(&field.definition.name),
            ..field.definition.clone()
        };
        let Change::FieldCreated(copy) = self.dispatch(Operation::CreateField { field: copy })?
        else {
            return Err(AnnotationLayerError::UnexpectedChange);
        };
        self.cloned_fields.insert(original, copy);
        Ok(copy)
    }

    /// A name like `name` that no field has.
    fn free_name(&self, name: &str) -> String {
        let view = self.document.engine.view();
        let taken: BTreeSet<_> = view
            .data()
            .fields
            .iter()
            .map(|field| field.definition.name.as_str())
            .collect();
        let mut number = 2_u64;
        loop {
            let candidate = format!("{name}_{number}");
            if !taken.contains(candidate.as_str()) {
                return candidate;
            }
            number = number.saturating_add(1);
        }
    }

    /// Makes one edit.
    fn dispatch(&mut self, operation: Operation) -> AnnotationLayerResult<Change> {
        let expected_revision = self.document.engine.view().data().revision;
        let event = self.document.engine.dispatch(AnnotationCommand {
            expected_revision,
            operation,
        })?;
        Ok(event.change)
    }

    /// The annotations on `page`, in the order of their identities.
    fn annotations_on(&self, page: u32) -> Vec<Annotation> {
        let view = self.document.engine.view();
        let annotations = view.data().annotations.iter();
        annotations
            .filter(|annotation| annotation.page.0 == page)
            .cloned()
            .collect()
    }

    /// The annotation `id`, unless it was deleted.
    fn annotation(&self, id: AnnotationId) -> Option<&Annotation> {
        self.document.engine.view().annotation(id)
    }

    /// The field `id`, unless it was deleted.
    fn field(&self, id: FieldId) -> Option<&Field> {
        self.document.engine.view().field(id)
    }
}
