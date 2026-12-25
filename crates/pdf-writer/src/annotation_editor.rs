//! Changes to the annotations and fields of an existing document.

use std::collections::{BTreeMap, BTreeSet};

use pdf_annotation_core::{
    fields::{Field, FieldId, FieldKind},
    kind::AnnotationKind,
    models::{Annotation, AnnotationId, DocumentData, NewAnnotation},
    pdf_data::NativeAnnotation,
    widgets::WidgetBinding,
};
use pdf_document::document::PdfDocument;
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
};

use crate::{
    annotation_baseline::AnnotationBaseline,
    annotation_object::AnnotationObject,
    document_assets::DocumentAssets,
    edited_annotation::EditedAnnotation,
    edited_annotation_list::EditedAnnotationList,
    edited_field::EditedField,
    edited_form::EditedForm,
    edited_objects::EditedObjects,
    edited_page_tree::EditedPageTree,
    entry_changes::EntryChanges,
    error::{WriteError, WriteResult},
    font::EmbeddedFont,
    form_font::FormFont,
    interactive_form::InteractiveFormBuilder,
    object_ref::ObjectRef,
    page::Page,
    to_pdf_object::ToPdfObject,
    widget_appearance::{WidgetAppearance, WidgetLayout},
};

/// How much the size of a widget may change, in points, before it is drawn anew. Moving it
/// rounds its edges.
const SIZE_TOLERANCE: f32 = 0.01;

/// Writes the difference between the annotations a document was read with and their edited
/// state.
pub(crate) struct AnnotationEditor<'a> {
    /// The document as it was read.
    document: &'a PdfDocument,
    /// The added and changed objects.
    assets: &'a mut DocumentAssets,
    /// The current page tree.
    tree: &'a EditedPageTree,
    /// The font of the text in new appearances.
    font: Option<ObjectRef<EmbeddedFont>>,
    /// The annotations as they were read.
    baseline: &'a AnnotationBaseline,
    /// The annotations now.
    edited: &'a DocumentData,
    /// The lists of annotations read so far, by the index of their page.
    lists: BTreeMap<usize, EditedAnnotationList>,
    /// The objects of the annotations located or created so far.
    located: BTreeMap<u32, ObjectId>,
    /// The objects of the existing fields located so far, which can no longer be found once
    /// their widgets are removed.
    located_fields: BTreeMap<FieldId, ObjectId>,
    /// The new annotations. A popup still changes the annotation it belongs to.
    created: BTreeMap<ObjectId, AnnotationObject>,
    /// The form.
    form: EditedForm<'a>,
    /// The new fields.
    new_fields: InteractiveFormBuilder,
    /// The fonts that new widgets of existing fields name.
    fonts: BTreeSet<FormFont>,
}

impl<'a> AnnotationEditor<'a> {
    /// Prepares to turn `baseline` into `edited`.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read.
    pub(crate) fn new(
        document: &'a PdfDocument,
        assets: &'a mut DocumentAssets,
        tree: &'a EditedPageTree,
        font: Option<ObjectRef<EmbeddedFont>>,
        baseline: &'a AnnotationBaseline,
        edited: &'a DocumentData,
    ) -> WriteResult<Self> {
        let form = EditedForm::read(document, &assets.objects)?;
        Ok(Self {
            document,
            assets,
            tree,
            font,
            baseline,
            edited,
            lists: BTreeMap::new(),
            located: BTreeMap::new(),
            located_fields: BTreeMap::new(),
            created: BTreeMap::new(),
            form,
            new_fields: InteractiveFormBuilder::default(),
            fonts: BTreeSet::new(),
        })
    }

    /// Writes all changes.
    ///
    /// # Errors
    /// Fails when an object cannot be read or a changed value cannot be written.
    pub(crate) fn apply(mut self) -> WriteResult<()> {
        self.add_fields()?;
        self.add_annotations()?;
        self.update_fields()?;
        self.update_annotations()?;
        self.remove_annotations()?;
        self.remove_fields()?;
        self.finish()
    }

    /// Collects the new fields. They are written once their widgets are known.
    fn add_fields(&mut self) -> WriteResult<()> {
        for field in &self.edited.fields {
            if self.baseline.field(field.id).is_none() {
                self.new_fields
                    .insert(field.clone(), &mut self.assets.objects)?;
            }
        }
        Ok(())
    }

    /// Adds the new annotations, popups last, since they refer to others.
    fn add_annotations(&mut self) -> WriteResult<()> {
        let edited = self.edited;
        let is_popup = |annotation: &&Annotation| {
            matches!(annotation.content.payload, AnnotationKind::Popup { .. })
        };
        let (popups, others): (Vec<_>, Vec<_>) = edited
            .annotations
            .iter()
            .filter(|annotation| self.baseline.annotation(annotation.id).is_none())
            .partition(is_popup);
        for annotation in others.into_iter().chain(popups) {
            self.add_annotation(annotation)?;
        }
        Ok(())
    }

    /// Adds the new annotation `annotation`, unless its page was removed.
    fn add_annotation(&mut self, annotation: &Annotation) -> WriteResult<()> {
        let list = self.list(annotation)?;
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
            AnnotationKind::Widget(binding) => self.add_widget(&new, binding, page)?,
            AnnotationKind::Popup { parent, .. } => {
                let parent = self.locate_parent(parent)?;
                let popup = AnnotationObject::popup(&new, page, parent)?;
                let reference = self.create(popup)?;
                self.link_popup(parent, Some(reference))?;
                reference
            }
            _ => {
                let object = AnnotationObject::drawn(&new, page, self.font, self.assets)?;
                self.create(object)?
            }
        };
        self.located.insert(annotation.id.0, reference.id());
        self.list(annotation)?.append(reference);
        Ok(())
    }

    /// Creates a widget and lists it with its field, which may be an existing one.
    fn add_widget(
        &mut self,
        annotation: &NewAnnotation,
        binding: WidgetBinding,
        page: ObjectRef<Page>,
    ) -> WriteResult<ObjectRef<AnnotationObject>> {
        let id = binding.field();
        let style = &annotation.content.style;
        let Some(field) = self.edited_field(id)? else {
            let field = self.new_fields.field(id)?;
            let object =
                AnnotationObject::widget(annotation, binding, field, page, self.font, self.assets)?;
            let reference = self.create(object)?;
            self.new_fields
                .display(id, reference, binding.option(), style)?;
            return Ok(reference);
        };
        let object = AnnotationObject::widget(
            annotation,
            binding,
            &field.after,
            page,
            self.font,
            self.assets,
        )?;
        let kind = &field.after.field.definition.content;
        self.fonts.insert(FormFont::of_field(kind, style));
        let reference = self.create(object)?;
        if let Some(separated) = field.add_widget(reference, &mut self.assets.objects)? {
            self.separate_widget(id, separated)?;
        }
        Ok(reference)
    }

    /// Lists `separated` in the place of the object that was both the field `id` and its
    /// widget.
    fn separate_widget(&mut self, id: FieldId, separated: ObjectId) -> WriteResult<()> {
        let baseline = self.baseline;
        let field = self.locate_field(id)?;
        for widget in baseline.widgets(id) {
            if self.locate(widget)? == field {
                if let Some(field) = field {
                    self.list(widget)?.replace(field, separated);
                }
                self.located.insert(widget.id.0, separated);
            }
        }
        Ok(())
    }

    /// Reserves an object for the new annotation `annotation`.
    fn create(&mut self, annotation: AnnotationObject) -> WriteResult<ObjectRef<AnnotationObject>> {
        let reference = self.assets.objects.reserve()?;
        self.created.insert(reference.id(), annotation);
        Ok(reference)
    }

    /// Makes the annotation `parent` refer to `popup`, or to none.
    fn link_popup(
        &mut self,
        parent: Option<ObjectId>,
        popup: Option<ObjectRef<AnnotationObject>>,
    ) -> WriteResult<()> {
        let Some(parent) = parent else {
            return Ok(());
        };
        if let Some(parent) = self.created.get_mut(&parent) {
            parent.popup = popup;
            return Ok(());
        }
        let mut changes = EntryChanges::default();
        changes.put(
            b"Popup",
            popup.map(|popup| ObjectVariant::Reference(popup.id())),
        );
        self.change(parent, changes)
    }

    /// Writes the changed values of existing fields.
    fn update_fields(&mut self) -> WriteResult<()> {
        let edited = self.edited;
        for field in &edited.fields {
            if !self.has_new_value(field) {
                continue;
            }
            let Some(field) = self.edited_field(field.id)? else {
                continue;
            };
            field.write_value(&mut self.assets.objects)?;
            self.form.remove_xfa();
        }
        Ok(())
    }

    /// Whether `field` is an existing one with another value than before.
    fn has_new_value(&self, field: &Field) -> bool {
        self.baseline
            .field(field.id)
            .is_some_and(|before| before.definition.content != field.definition.content)
    }

    /// Writes the changes to existing annotations.
    fn update_annotations(&mut self) -> WriteResult<()> {
        let (baseline, edited) = (self.baseline, self.edited);
        for after in &edited.annotations {
            let Some(before) = baseline.annotation(after.id) else {
                continue;
            };
            if let AnnotationKind::Widget(binding) = after.content.payload {
                self.update_widget(before, after, binding)?;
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
        let list = self.list(after)?;
        let (page, has_page) = (list.page(), list.has_page);
        let Some(object) = self.locate(after)?.filter(|_| has_page) else {
            return Ok(());
        };
        let parent_before = self.locate_parent(before.content.payload.popup_parent())?;
        let parent_after = self.locate_parent(after.content.payload.popup_parent())?;
        let annotation = EditedAnnotation {
            before,
            after,
            page,
            font: self.font,
            parent_before,
            parent_after,
        };
        let changes = annotation.changes(self.assets)?;
        self.change(object, changes)?;
        if parent_before != parent_after {
            self.link_popup(parent_before, None)?;
            self.link_popup(parent_after, Some(ObjectRef::from_id(object)))?;
        }
        Ok(())
    }

    /// Writes the changes to a widget, and what it shows of its field.
    fn update_widget(
        &mut self,
        before: &Annotation,
        after: &Annotation,
        binding: WidgetBinding,
    ) -> WriteResult<()> {
        let mut changes = EntryChanges::default();
        let objects = &mut self.assets.objects;
        if before.metadata.flags != after.metadata.flags {
            let flags = i64::from(after.metadata.flags.bits()).to_pdf_object(objects)?;
            changes.put(b"F", Some(flags));
        }
        let (from, bounds) = (before.content.bounds()?, after.content.bounds()?);
        if from != bounds {
            changes.put(b"Rect", Some(bounds.to_pdf_object(objects)?));
        }

        let has_new_value = self
            .edited
            .fields
            .iter()
            .any(|field| field.id == binding.field() && self.has_new_value(field));
        let is_resized = (from.width() - bounds.width()).abs() > SIZE_TOLERANCE
            || (from.height() - bounds.height()).abs() > SIZE_TOLERANCE;
        if !has_new_value && !is_resized && changes.is_empty() {
            return Ok(());
        }
        let Some(object) = self.locate(after)? else {
            return Ok(());
        };
        if (has_new_value || is_resized)
            && let Some(field) = self.edited_field(binding.field())?
        {
            if has_new_value {
                field.clear_widget_value(object, &mut self.assets.objects)?;
            }
            self.show_field(&field, before, after, binding, &mut changes)?;
        }
        self.change(object, changes)
    }

    /// Adds to `changes` what makes an existing widget show its field.
    fn show_field(
        &mut self,
        field: &EditedField<'_>,
        before: &Annotation,
        after: &Annotation,
        binding: WidgetBinding,
        changes: &mut EntryChanges,
    ) -> WriteResult<()> {
        let kind = &field.after.field.definition.content;
        match kind {
            // Viewers fit the existing appearance of a button into its new rectangle.
            FieldKind::Checkbox(_) | FieldKind::CheckboxGroup(_) | FieldKind::Radio(_) => {
                if !field.has_new_value() {
                    return Ok(());
                }
                if let Some(state) = field.state_change(before) {
                    changes.merge(state);
                    return Ok(());
                }
            }
            FieldKind::Text(_) | FieldKind::ListBox(_) | FieldKind::ComboBox(_) => {}
            _ => return Ok(()),
        }
        if !self.list(after)?.has_page {
            return Ok(());
        }
        let layout = match before.source().map(|source| &source.kind) {
            Some(NativeAnnotation::Widget(widget)) => WidgetLayout::from(&**widget),
            _ => WidgetLayout::default(),
        };
        let appearance = WidgetAppearance {
            kind,
            state: field.after.states.of(binding),
            style: &after.content.style,
            bounds: after.content.bounds()?,
            layout,
            font: self.font,
        };
        let streams = appearance.draw(self.assets)?;
        let objects = &mut self.assets.objects;
        let state = streams
            .state()
            .map(|state| state.to_pdf_object(objects))
            .transpose()?;
        changes.put(b"AS", state);
        changes.put(b"AP", Some(streams.to_pdf_object(objects)?));
        Ok(())
    }

    /// Removes the deleted annotations, popups first, since others refer to them.
    fn remove_annotations(&mut self) -> WriteResult<()> {
        let baseline = self.baseline;
        let is_popup = |annotation: &&Annotation| {
            matches!(annotation.content.payload, AnnotationKind::Popup { .. })
        };
        let (popups, others): (Vec<_>, Vec<_>) = baseline
            .data()
            .annotations
            .iter()
            .filter(|annotation| !self.is_kept(annotation.id))
            .partition(is_popup);
        for popup in popups {
            let parent = self.locate_parent(popup.content.payload.popup_parent())?;
            self.link_popup(parent, None)?;
            self.remove_annotation(popup)?;
        }
        for annotation in others {
            self.remove_unread_popup(annotation)?;
            self.remove_annotation(annotation)?;
        }
        Ok(())
    }

    /// Whether the annotation `id` still exists.
    fn is_kept(&self, id: AnnotationId) -> bool {
        self.edited
            .annotations
            .iter()
            .any(|annotation| annotation.id == id)
    }

    /// Removes the deleted annotation `annotation`.
    fn remove_annotation(&mut self, annotation: &Annotation) -> WriteResult<()> {
        let Some(object) = self.locate(annotation)? else {
            return Ok(());
        };
        let field = match annotation.content.payload.bound_field() {
            Some(field) => self.edited_field(field)?,
            None => None,
        };
        self.list(annotation)?.remove(object);
        // Several pages may list the same object.
        if self.is_object_kept(object) {
            return Ok(());
        }
        match field {
            Some(field) => field.remove_widget(object, &mut self.assets.objects),
            // The object may hold the field as well, whose place in the form is needed to
            // remove it.
            None if self.is_field_object(annotation, object)? => Ok(()),
            None => {
                self.assets.objects.replace(object, ObjectVariant::Null);
                Ok(())
            }
        }
    }

    /// Whether `object` holds the field that the widget `annotation` displays.
    fn is_field_object(&mut self, annotation: &Annotation, object: ObjectId) -> WriteResult<bool> {
        match annotation.content.payload.bound_field() {
            Some(field) => Ok(self.locate_field(field)? == Some(object)),
            None => Ok(false),
        }
    }

    /// Whether an annotation that still exists was read from `object`.
    fn is_object_kept(&self, object: ObjectId) -> bool {
        self.baseline
            .data()
            .annotations
            .iter()
            .filter(|annotation| {
                let number = annotation.source().and_then(|source| source.object_number);
                number == Some(object.number)
            })
            .any(|annotation| self.is_kept(annotation.id))
    }

    /// Removes the popup of the deleted annotation `parent`, if the document has one that
    /// could not be read as an annotation.
    fn remove_unread_popup(&mut self, parent: &Annotation) -> WriteResult<()> {
        let Some(object) = self.locate(parent)? else {
            return Ok(());
        };
        let entries: Dictionary = EditedObjects::new(self.document, &self.assets.objects)
            .reader()
            .read_indirect(object)?;
        let Some(ObjectVariant::Reference(popup)) = entries.get(b"Popup") else {
            return Ok(());
        };
        if self.is_object_kept(*popup) {
            return Ok(());
        }
        self.list(parent)?.remove(*popup);
        self.assets.objects.replace(*popup, ObjectVariant::Null);
        Ok(())
    }

    /// Removes the deleted fields.
    fn remove_fields(&mut self) -> WriteResult<()> {
        let baseline = self.baseline;
        for field in &baseline.data().fields {
            if self.edited.fields.iter().any(|kept| kept.id == field.id) {
                continue;
            }
            if let Some(object) = self.locate_field(field.id)? {
                self.form.remove_field(object, &mut self.assets.objects)?;
                self.form.remove_xfa();
            }
        }
        Ok(())
    }

    /// Writes the new annotations, the new fields and the lists of both.
    fn finish(mut self) -> WriteResult<()> {
        let objects = &mut self.assets.objects;
        if !self.new_fields.is_empty() {
            self.fonts.extend(&self.new_fields.fonts);
            self.form.add_fields(&self.new_fields, objects)?;
            self.form.remove_xfa();
        }
        self.form.add_fonts(&self.fonts, objects)?;
        self.form.write(objects)?;
        for (object, annotation) in &self.created {
            objects.fill(ObjectRef::from_id(*object), annotation)?;
        }
        for list in self.lists.into_values() {
            list.write(self.document, objects)?;
        }
        Ok(())
    }

    /// Makes `changes` in the dictionary `object`.
    fn change(&mut self, object: ObjectId, changes: EntryChanges) -> WriteResult<()> {
        if changes.is_empty() {
            return Ok(());
        }
        self.assets
            .objects
            .edit_dictionary(self.document, object, |entries| changes.apply(entries))
    }

    /// The annotations of the page `annotation` is on.
    fn list(&mut self, annotation: &Annotation) -> WriteResult<&mut EditedAnnotationList> {
        let index = AnnotationBaseline::page_index(annotation);
        let page = self
            .tree
            .source_pages
            .get(index)
            .ok_or(WriteError::PageOutOfRange(index))?;
        Ok(self.lists.entry(index).or_insert_with(|| {
            EditedAnnotationList::load(
                *page,
                self.tree.lists(*page),
                self.document,
                &self.assets.objects,
            )
        }))
    }

    /// The object of an existing or new annotation; `None` when it is on a removed page and
    /// was not written.
    fn locate(&mut self, annotation: &Annotation) -> WriteResult<Option<ObjectId>> {
        if let Some(object) = self.located.get(&annotation.id.0) {
            return Ok(Some(*object));
        }
        let Some(position) = self.baseline.position(annotation.id) else {
            return Ok(None);
        };
        self.list(annotation)?;
        let index = AnnotationBaseline::page_index(annotation);
        let Some(list) = self.lists.get_mut(&index) else {
            return Ok(None);
        };
        let object = list.object_at(position, &mut self.assets.objects)?;
        if let Some(object) = object {
            self.located.insert(annotation.id.0, object);
        }
        Ok(object)
    }

    /// The object of the annotation `parent`, which a popup belongs to.
    fn locate_parent(&mut self, parent: Option<AnnotationId>) -> WriteResult<Option<ObjectId>> {
        let Some(parent) = parent else {
            return Ok(None);
        };
        if let Some(object) = self.located.get(&parent.0) {
            return Ok(Some(*object));
        }
        let baseline = self.baseline;
        match baseline.annotation(parent) {
            Some(parent) => self.locate(parent),
            None => Ok(None),
        }
    }

    /// The object holding the existing field `id`: that of its widget if the widget has a
    /// name, or no field above it, and the one above otherwise.
    fn locate_field(&mut self, id: FieldId) -> WriteResult<Option<ObjectId>> {
        if let Some(object) = self.located_fields.get(&id) {
            return Ok(Some(*object));
        }
        let baseline = self.baseline;
        let Some(widget) = baseline.widgets(id).next() else {
            return Ok(None);
        };
        let Some(object) = self.locate(widget)? else {
            return Ok(None);
        };
        let reader = EditedObjects::new(self.document, &self.assets.objects).reader();
        let entries: Dictionary = reader.read_indirect(object)?;
        let has_parent = reader
            .optional::<Dictionary>(&entries, b"Parent")?
            .is_some();
        let field = match entries.get(b"Parent") {
            Some(ObjectVariant::Reference(parent)) if has_parent && entries.get(b"T").is_none() => {
                *parent
            }
            _ => object,
        };
        self.located_fields.insert(id, field);
        Ok(Some(field))
    }

    /// The field `id` with its changes; `None` when it is a new or deleted one.
    fn edited_field(&mut self, id: FieldId) -> WriteResult<Option<EditedField<'a>>> {
        let (baseline, edited) = (self.baseline, self.edited);
        let after = edited.fields.iter().find(|field| field.id == id);
        let (Some(before), Some(after)) = (baseline.field(id), after) else {
            return Ok(None);
        };
        let object = self.locate_field(id)?;
        Ok(object.map(|object| {
            EditedField::new(self.document, object, before, after, baseline.widgets(id))
        }))
    }
}
