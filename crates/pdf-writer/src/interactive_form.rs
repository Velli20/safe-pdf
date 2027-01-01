//! The document's form.

use std::collections::{BTreeMap, BTreeSet};

use num_traits::ToPrimitive;
use pdf_annotation_core::{
    Validate,
    error::ValidationError,
    field_calculator::FieldCalculator,
    fields::{Field, FieldId, NewField, OptionId},
    style::ResolvedStyle,
};
use pdf_document_edit::{
    edited_form::{EditedForm, SIGNED_FORM_FLAGS},
    stored_field::StoredField,
};
use pdf_object_reader::{object_id::ObjectId, object_variant::ObjectVariant};
use pdf_object_writer::{
    DictionaryEncoder, ObjectRef, ObjectStore, ObjectWriteError, ObjectWriteResult, ToPdfEntries,
    ToPdfObject,
};

use crate::{
    annotation_object::AnnotationObject,
    edited_document::EditedDocument,
    error::{WriteError, WriteResult},
    field_object::{DisplayingWidget, FieldObject, FieldPlace, PlacedField},
    field_tree::{FieldNode, FieldNodeContent, FieldTree},
    form_font::FormFont,
    page::Page,
    signature::SignatureRequest,
    signature_field::{PlacedSignatureField, SignatureField},
};

/// The interactive form of a document. A form without fields is not written.
#[derive(Debug, Default)]
pub(crate) struct InteractiveFormBuilder {
    /// The fields by identity. Each is written once its widgets are known.
    fields: BTreeMap<FieldId, FieldObject>,
    /// The names of the fields.
    pub(crate) names: FieldTree,
    /// The fonts the default appearances of widgets name.
    pub(crate) fonts: BTreeSet<FormFont>,
    /// Whether one of the fields holds a signature.
    is_signed: bool,
}

impl InteractiveFormBuilder {
    /// Whether the form has no fields.
    #[must_use]
    pub(crate) fn is_empty(&self) -> bool {
        self.names.nodes.is_empty()
    }

    /// Adds a field that no widget displays yet.
    ///
    /// # Errors
    /// Fails when the field is invalid, or its name is, or is taken.
    pub(crate) fn add(
        &mut self,
        definition: NewField,
        objects: &mut ObjectStore,
    ) -> WriteResult<FieldId> {
        let id = self
            .fields
            .len()
            .to_u32()
            .and_then(|count| count.checked_add(1))
            .map(FieldId)
            .ok_or(ObjectWriteError::TooManyObjects)?;
        self.insert(Field { id, definition }, objects)?;
        Ok(id)
    }

    /// Adds a field that has an identity already and that no widget displays yet.
    ///
    /// # Errors
    /// Fails as [`Self::add`] does.
    pub(crate) fn insert(&mut self, field: Field, objects: &mut ObjectStore) -> WriteResult<()> {
        let Field { id, definition } = &field;
        definition.validate().map_err(ValidationError::from)?;
        let id = *id;
        self.names
            .insert(&definition.name, FieldNodeContent::Field(id))?;
        self.fields
            .insert(id, FieldObject::new(field, objects.reserve()?));
        Ok(())
    }

    /// The field with the identity `id`.
    ///
    /// # Errors
    /// Fails when there is none.
    pub(crate) fn field(&self, id: FieldId) -> WriteResult<&FieldObject> {
        self.fields.get(&id).ok_or(WriteError::UnknownField(id))
    }

    /// Lists `widget`, which has the style `style`, as displaying the field `id` or its
    /// option `option`.
    ///
    /// # Errors
    /// Fails when there is no such field.
    pub(crate) fn display(
        &mut self,
        id: FieldId,
        widget: ObjectRef<AnnotationObject>,
        option: Option<OptionId>,
        style: &ResolvedStyle,
    ) -> WriteResult<()> {
        let field = self
            .fields
            .get_mut(&id)
            .ok_or(WriteError::UnknownField(id))?;
        field.widgets.push(DisplayingWidget {
            reference: widget,
            option,
        });
        let font = FormFont::of_field(&field.field.definition.content, style);
        self.fonts.insert(font);
        Ok(())
    }

    /// Adds a signature field on `page` and its value, with the signature itself still
    /// missing.
    ///
    /// # Errors
    /// Fails when the name of the field is invalid or taken.
    pub(crate) fn add_signature(
        &mut self,
        request: &SignatureRequest<'_>,
        page: ObjectRef<Page>,
        objects: &mut ObjectStore,
    ) -> WriteResult<SignatureField> {
        let field = SignatureField {
            signature: objects.add(request)?.id(),
            widget: objects.reserve()?,
            name: request.field_name.clone(),
            page,
        };
        let content = FieldNodeContent::Signature(field.clone());
        self.names.insert(&request.field_name, content)?;
        self.is_signed = true;
        Ok(field)
    }

    /// Writes the fields with the groups their names describe, and returns the form; `None`
    /// when there are no fields.
    ///
    /// # Errors
    /// Fails when the value of a field cannot be written or no object numbers are left.
    pub(crate) fn write(&self, objects: &mut ObjectStore) -> WriteResult<Option<ObjectRef<Self>>> {
        if self.is_empty() {
            return Ok(None);
        }
        let fields = self.write_fields(&self.names, None, objects)?;
        let mut fonts = DictionaryEncoder::new(objects);
        for font in &self.fonts {
            fonts.indirect(font.resource_name(), font)?;
        }
        let fonts = fonts.finish();
        let mut resources = DictionaryEncoder::new(objects);
        resources.object(b"Font", fonts);
        let resources = resources.finish();

        let definitions = self.fields.values().map(|object| &object.field);
        let calculated = FieldCalculator::new(definitions).order().into_iter();
        let calculated = calculated.filter_map(|id| Some(self.fields.get(&id)?.reference.id()));
        let form = objects.add(&FormDictionary {
            fields,
            calculated: calculated.collect(),
            resources,
            is_signed: self.is_signed,
        })?;
        Ok(Some(ObjectRef::from_id(form.id())))
    }

    /// Writes the fields and groups in `tree`, which are in the group `group`, and returns
    /// references to them.
    fn write_fields(
        &self,
        tree: &FieldTree,
        group: Option<ObjectId>,
        objects: &mut ObjectStore,
    ) -> WriteResult<Vec<ObjectId>> {
        tree.nodes
            .iter()
            .map(|node| self.write_node(node, group, objects))
            .collect()
    }

    /// Writes the fields and lists them in `form`, the form of `document`, in the groups it
    /// already has where their names say so.
    ///
    /// # Errors
    /// Fails when a name is taken or the value of a field cannot be written.
    pub(crate) fn write_to(
        &self,
        form: &mut EditedForm,
        document: &mut EditedDocument,
    ) -> WriteResult<()> {
        self.place(&self.names, None, form, document)
    }

    /// Writes the fields and groups in `tree` below the existing group `group` of `form`.
    fn place(
        &self,
        tree: &FieldTree,
        group: Option<ObjectId>,
        form: &mut EditedForm,
        document: &mut EditedDocument,
    ) -> WriteResult<()> {
        let mut members = form.members(group, document.objects())?;
        let count = members.len();
        for node in &tree.nodes {
            let reader = document.reader();
            let named = members
                .iter()
                .take(count)
                .filter_map(|member| StoredField::from_member(member, &reader).ok())
                .find(|existing| existing.name(&reader).as_ref() == Some(&node.name));
            drop(reader);
            let Some(named) = named else {
                let object = self.write_node(node, group, &mut document.assets.objects)?;
                members.push(ObjectVariant::Reference(object));
                continue;
            };
            match (named.as_group(), &node.content) {
                (Some(group), FieldNodeContent::Group(tree)) => {
                    self.place(tree, Some(group), form, document)?;
                }
                _ => return Err(WriteError::FieldNameTaken(node.name.clone())),
            }
        }
        if members.len() > count {
            form.set_members(group, members, &mut document.editor())?;
        }
        Ok(())
    }

    /// Writes the field or group `node`, which is in the group `group`, and returns a
    /// reference to it.
    ///
    /// # Errors
    /// Fails as [`Self::write`] does.
    fn write_node(
        &self,
        node: &FieldNode,
        group: Option<ObjectId>,
        objects: &mut ObjectStore,
    ) -> WriteResult<ObjectId> {
        let place = FieldPlace {
            name: &node.name,
            group,
        };
        let object = match &node.content {
            FieldNodeContent::Field(id) => {
                let object = self.field(*id)?;
                let reference = object.reference.id();
                let field = PlacedField { object, place };
                objects.define(reference, &field)?;
                reference
            }
            FieldNodeContent::Signature(field) => {
                let reference = field.widget.id();
                let field = PlacedSignatureField { field, place };
                objects.define(reference, &field)?;
                reference
            }
            FieldNodeContent::Group(tree) => {
                let reference = objects.allocate()?;
                let kids = self.write_fields(tree, Some(reference), objects)?;
                let field_group = FieldGroup { place, kids };
                objects.define(reference, &field_group)?;
                reference
            }
        };
        Ok(object)
    }
}

/// A group of fields.
struct FieldGroup<'a> {
    /// Where it is in the form.
    place: FieldPlace<'a>,
    /// The fields and groups in it.
    kids: Vec<ObjectId>,
}

impl ToPdfObject for FieldGroup<'_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        self.place.describe(&mut dictionary)?;
        dictionary.entry(b"Kids", self.kids.as_slice())?;
        Ok(dictionary.finish())
    }
}

/// The form with its fields written.
struct FormDictionary {
    /// The fields and groups that are in no group.
    fields: Vec<ObjectId>,
    /// The calculated fields, in the order in which they are calculated.
    calculated: Vec<ObjectId>,
    /// The fonts of default appearances.
    resources: ObjectVariant,
    /// Whether one of the fields holds a signature.
    is_signed: bool,
}

impl ToPdfObject for FormDictionary {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.entry(b"Fields", self.fields.as_slice())?;
        if !self.calculated.is_empty() {
            dictionary.entry(b"CO", self.calculated.as_slice())?;
        }
        dictionary.object(b"DR", self.resources.clone());
        if self.is_signed {
            dictionary.entry(b"SigFlags", &SIGNED_FORM_FLAGS)?;
        }
        Ok(dictionary.finish())
    }
}
