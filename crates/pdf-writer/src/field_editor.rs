//! Changes to the fields of an existing document and the widgets that display them.

use std::collections::BTreeSet;

use pdf_annotation_core::{
    field_behavior::FieldCalculation,
    field_calculator::FieldCalculator,
    fields::{Field, FieldKind},
    models::{Annotation, NewAnnotation},
    pdf_data::NativeAnnotation,
    widgets::WidgetBinding,
};
use pdf_document_edit::{
    edited_form::EditedForm,
    entry_changes::EntryChanges,
    field_references::FieldReferences,
    field_renaming::{FieldRenaming, RenamedFieldObject},
};
use pdf_font_embedding::EmbeddedFont;
use pdf_object_reader::object_variant::ObjectVariant;
use pdf_object_writer::{ObjectRef, ToPdfObject};

use crate::{
    annotation_object::AnnotationObject,
    annotation_store::AnnotationStore,
    edited_annotations::EditedAnnotations,
    edited_document::EditedDocument,
    edited_field::EditedField,
    error::WriteResult,
    form_font::FormFont,
    interactive_form::InteractiveFormBuilder,
    page::Page,
    widget_appearance::{WidgetAppearance, WidgetLayout},
};

/// How much the size of a widget may change, in points, before it is drawn anew. Moving it
/// rounds its edges.
const SIZE_TOLERANCE: f32 = 0.01;

/// Writes the difference between the fields a document was read with and their edited state.
pub(crate) struct FieldEditor<'a> {
    /// The annotations and fields before and after they were edited.
    edits: &'a EditedAnnotations<'a>,
    /// The font of the text in new appearances.
    font: Option<ObjectRef<EmbeddedFont>>,
    /// The form.
    form: EditedForm,
    /// The new fields.
    new_fields: InteractiveFormBuilder,
    /// The fonts that new widgets of existing fields name.
    fonts: BTreeSet<FormFont>,
}

impl<'a> FieldEditor<'a> {
    /// Prepares to change the fields of `form`.
    pub(crate) fn new(
        edits: &'a EditedAnnotations<'a>,
        font: Option<ObjectRef<EmbeddedFont>>,
        form: EditedForm,
    ) -> Self {
        Self {
            edits,
            font,
            form,
            new_fields: InteractiveFormBuilder::default(),
            fonts: BTreeSet::new(),
        }
    }

    /// Collects the new fields. They are written once their widgets are known.
    ///
    /// # Errors
    /// Fails when a field is invalid or two have the same name.
    pub(crate) fn add_fields(&mut self, annotations: &mut AnnotationStore<'_>) -> WriteResult<()> {
        for field in &self.edits.after.data.fields {
            if self.edits.before.field(field.id).is_none() {
                self.new_fields
                    .insert(field.clone(), &mut annotations.document.assets.objects)?;
            }
        }
        Ok(())
    }

    /// Creates a widget and lists it with its field, which may be an existing one.
    ///
    /// # Errors
    /// Fails when there is no such field, or the widget cannot be drawn.
    pub(crate) fn add_widget(
        &mut self,
        annotation: &NewAnnotation,
        binding: WidgetBinding,
        page: ObjectRef<Page>,
        annotations: &mut AnnotationStore<'_>,
    ) -> WriteResult<ObjectRef<AnnotationObject>> {
        let id = binding.field();
        let style = &annotation.content.style;
        let existing = annotations.field(id)?;
        let field = match &existing {
            Some(existing) => &existing.after,
            None => self.new_fields.field(id)?,
        };
        let object = AnnotationObject::widget(
            annotation,
            binding,
            field,
            page,
            self.font,
            &mut annotations.document.assets,
        )?;
        let reference = annotations.create(object)?;
        let Some(field) = existing else {
            self.new_fields
                .display(id, reference, binding.option(), style)?;
            return Ok(reference);
        };
        let kind = &field.after.field.definition.content;
        self.fonts.insert(FormFont::of_field(kind, style));
        if let Some(separated) =
            field.add_widget(reference, binding.option(), annotations.document)?
        {
            annotations.separate_widget(id, separated)?;
        }
        Ok(reference)
    }

    /// Writes the changed definitions and values of existing fields, except for their names.
    ///
    /// # Errors
    /// Fails when a field cannot be read or its definition cannot be written.
    pub(crate) fn update_fields(
        &mut self,
        annotations: &mut AnnotationStore<'_>,
    ) -> WriteResult<()> {
        for field in &self.edits.after.data.fields {
            if !self.edits.has_new_definition(field.id) {
                continue;
            }
            let Some(field) = annotations.field(field.id)? else {
                continue;
            };
            field.write_definition(annotations.document)?;
            self.form.remove_xfa();
        }
        Ok(())
    }

    /// Writes the changes to a widget, and what it shows of its field.
    ///
    /// # Errors
    /// Fails when the widget or its field cannot be read, or the widget cannot be drawn.
    pub(crate) fn update_widget(
        &self,
        before: &Annotation,
        after: &Annotation,
        binding: WidgetBinding,
        annotations: &mut AnnotationStore<'_>,
    ) -> WriteResult<()> {
        let mut changes = EntryChanges::default();
        let objects = &mut annotations.document.assets.objects;
        if before.metadata.flags != after.metadata.flags {
            let flags = i64::from(after.metadata.flags.bits()).to_pdf_object(objects)?;
            changes.put(b"F", Some(flags));
        }
        let (from, bounds) = (before.content.bounds()?, after.content.bounds()?);
        if from != bounds {
            changes.put(b"Rect", Some(bounds.to_pdf_object(objects)?));
        }

        let has_new_value = self.edits.shows_new_value(binding.field());
        let is_resized = (from.width() - bounds.width()).abs() > SIZE_TOLERANCE
            || (from.height() - bounds.height()).abs() > SIZE_TOLERANCE;
        if !has_new_value && !is_resized && changes.is_empty() {
            return Ok(());
        }
        let Some(object) = annotations.locate(after)? else {
            return Ok(());
        };
        if (has_new_value || is_resized)
            && let Some(field) = annotations.field(binding.field())?
        {
            if has_new_value {
                field.clear_widget_value(object, annotations.document)?;
            }
            let shown = self.shown_changes(&field, before, after, binding, annotations)?;
            changes.merge(shown);
        }
        annotations.change(object, changes)
    }

    /// What makes an existing widget show its field.
    fn shown_changes(
        &self,
        field: &EditedField,
        before: &Annotation,
        after: &Annotation,
        binding: WidgetBinding,
        annotations: &mut AnnotationStore<'_>,
    ) -> WriteResult<EntryChanges> {
        let unchanged = EntryChanges::default();
        let kind = &field.after.field.definition.content;
        match kind {
            // Viewers fit the existing appearance of a button into its new rectangle.
            FieldKind::Checkbox(_) | FieldKind::CheckboxGroup(_) | FieldKind::Radio(_) => {
                if !field.has_new_value() {
                    return Ok(unchanged);
                }
                if let Some(state) = field.state_change(before, binding) {
                    return Ok(state);
                }
            }
            FieldKind::Text(_) | FieldKind::ListBox(_) | FieldKind::ComboBox(_) => {}
            _ => return Ok(unchanged),
        }
        if !annotations.list(after)?.has_page {
            return Ok(unchanged);
        }
        let layout = match before.source().map(|source| &source.kind) {
            Some(NativeAnnotation::Widget(widget)) => WidgetLayout::from(&**widget),
            _ => WidgetLayout::default(),
        };
        let appearance = WidgetAppearance {
            kind,
            format: &field.after.field.definition.behavior.format,
            state: field.after.states.of(binding),
            style: &after.content.style,
            bounds: after.content.bounds()?,
            layout,
            font: self.font,
        };
        let assets = &mut annotations.document.assets;
        let drawn = appearance.draw(assets)?;
        Ok(drawn.changes(&mut assets.objects)?)
    }

    /// Removes the deleted fields.
    ///
    /// # Errors
    /// Fails when a field cannot be read.
    pub(crate) fn remove_fields(
        &mut self,
        annotations: &mut AnnotationStore<'_>,
    ) -> WriteResult<()> {
        for field in &self.edits.before.data.fields {
            if self.edits.after.field(field.id).is_some() {
                continue;
            }
            if let Some(object) = annotations.locate_field(field.id)? {
                self.form
                    .remove_field(object, &mut annotations.document.editor())?;
                self.form.remove_xfa();
            }
        }
        Ok(())
    }

    /// Gives the existing fields their new names, also in the actions that name them. Returns
    /// the old names that scripts still use.
    ///
    /// # Errors
    /// Fails when a name is taken or a field cannot be read.
    pub(crate) fn rename_fields(
        &mut self,
        annotations: &mut AnnotationStore<'_>,
    ) -> WriteResult<BTreeSet<String>> {
        let mut renamed = Vec::new();
        for before in &self.edits.before.data.fields {
            let from = &before.definition.name;
            let after = self.edits.after.field(before.id);
            let Some(to) = after.map(|field| &field.definition.name) else {
                continue;
            };
            if to == from {
                continue;
            }
            if let Some(object) = annotations.locate_field(before.id)? {
                renamed.push(RenamedFieldObject {
                    object,
                    from: from.clone(),
                    to: to.clone(),
                });
            }
        }
        if renamed.is_empty() {
            return Ok(BTreeSet::new());
        }
        let document = &mut annotations.document.editor();
        FieldRenaming {
            form: &mut self.form,
            renamed: &renamed,
        }
        .apply(document)?;
        // Nothing can have referred to a field without a name.
        renamed.retain(|renamed| !renamed.from.is_empty());
        Ok(FieldReferences::update(&renamed, document)?)
    }

    /// Lists the calculated fields in the order in which they depend on each other, if one was
    /// added or removed or is calculated in another way. Those with scripts that are not
    /// understood keep their places.
    fn order_calculations(&mut self, annotations: &mut AnnotationStore<'_>) -> WriteResult<()> {
        let edits = self.edits;
        let calculation = |field: &'a Field| &field.definition.behavior.calculation;
        let is_same = |field: &Field| {
            let before = edits.before.field(field.id).map(calculation);
            before.unwrap_or(&FieldCalculation::None) == &field.definition.behavior.calculation
        };
        let is_removed = |field: &Field| edits.after.field(field.id).is_none();
        if edits.after.data.fields.iter().all(is_same)
            && !edits.before.data.fields.iter().any(is_removed)
        {
            return Ok(());
        }
        let mut order = self.form.calculated_fields(annotations.document.objects());
        for field in &edits.after.data.fields {
            if *calculation(field) == FieldCalculation::None
                && !is_same(field)
                && let Some(object) = annotations.locate_field(field.id)?
            {
                order.retain(|listed| *listed != object);
            }
        }
        let mut dependent = Vec::new();
        for id in FieldCalculator::new(&edits.after.data.fields).order() {
            let object = match annotations.locate_field(id)? {
                Some(object) => object,
                None if edits.before.field(id).is_none() => {
                    self.new_fields.field(id)?.reference.id()
                }
                None => continue,
            };
            if !order.contains(&object) {
                order.push(object);
            }
            dependent.push(object);
        }
        let places = order.iter_mut().filter(|place| dependent.contains(place));
        for (place, object) in places.zip(&dependent) {
            *place = *object;
        }
        self.form.set_calculated_fields(order);
        Ok(())
    }

    /// Writes the new fields and the form.
    ///
    /// # Errors
    /// Fails when the name of a new field is taken or its value cannot be written.
    pub(crate) fn write(mut self, annotations: &mut AnnotationStore<'_>) -> WriteResult<()> {
        self.order_calculations(annotations)?;
        let document = &mut *annotations.document;
        if !self.new_fields.is_empty() {
            self.fonts.extend(&self.new_fields.fonts);
            self.new_fields.write_to(&mut self.form, document)?;
            self.form.remove_xfa();
        }
        self.add_fonts(document)?;
        Ok(self.form.write(&mut document.editor())?)
    }

    /// Adds the fonts the form has no font by the same name for.
    fn add_fonts(&mut self, document: &mut EditedDocument) -> WriteResult<()> {
        let mut known = self.form.fonts(document.objects())?;
        let count = known.len();
        for font in &self.fonts {
            if known.get(font.resource_name()).is_none() {
                let object = document.assets.objects.add(font)?;
                known.insert(font.resource_name(), ObjectVariant::Reference(object.id()));
            }
        }
        if known.len() > count {
            self.form.set_fonts(known, document.objects())?;
        }
        Ok(())
    }
}
