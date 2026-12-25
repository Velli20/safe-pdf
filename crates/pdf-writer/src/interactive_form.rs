//! The document's form.

use std::collections::{BTreeMap, BTreeSet};

use num_traits::ToPrimitive;
use pdf_annotation_core::{
    Validate,
    error::ValidationError,
    fields::{Field, FieldId, NewField, OptionId},
    style::ResolvedStyle,
};
use pdf_object_reader::{object_id::ObjectId, object_variant::ObjectVariant};

use crate::{
    annotation_object::AnnotationObject,
    dictionary_encoder::DictionaryEncoder,
    error::{WriteError, WriteResult},
    field_object::{DisplayingWidget, FieldObject, PlacedField},
    field_tree::{FieldNode, FieldNodeContent, FieldTree},
    form_font::FormFont,
    object_ref::ObjectRef,
    object_store::ObjectStore,
    signature::{SignatureRequest, SignatureValue},
    to_pdf_object::{TextString, ToPdfObject},
};

/// The interactive form of a document. A form without fields is not written.
#[derive(Debug, Default)]
pub struct InteractiveFormBuilder {
    /// The fields by identity. Each is written once its widgets are known.
    fields: BTreeMap<FieldId, FieldObject>,
    /// The names of the fields.
    pub(crate) names: FieldTree,
    /// The fonts the default appearances of widgets name.
    pub(crate) fonts: BTreeSet<FormFont>,
    /// The signature, for which the form declares that it may only be appended to.
    signature: Option<ObjectRef<SignatureValue>>,
}

impl InteractiveFormBuilder {
    /// Whether the form has no fields.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty() && self.signature.is_none()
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
            .ok_or(WriteError::TooManyObjects)?;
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
        self.names.insert(&definition.name, id)?;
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

    /// Adds a signature field and its value, with the signature itself still missing.
    ///
    /// # Errors
    /// Fails when the document has no object numbers left.
    #[expect(unused_variables, reason = "not implemented yet")]
    pub fn add_signature(
        &mut self,
        request: &SignatureRequest<'_>,
        objects: &mut ObjectStore,
    ) -> WriteResult<ObjectRef<SignatureValue>> {
        todo!("add the field and a signature dictionary with room for the signature")
    }

    /// Writes the fields with the groups their names describe, and returns the form.
    ///
    /// # Errors
    /// Fails when the value of a field cannot be written or no object numbers are left.
    pub(crate) fn write(&self, objects: &mut ObjectStore) -> WriteResult<ObjectRef<Self>> {
        let fields = self.write_fields(&self.names, None, objects)?;
        let mut fonts = DictionaryEncoder::new(objects);
        for font in &self.fonts {
            fonts.indirect(font.resource_name(), font)?;
        }
        let fonts = fonts.finish();
        let mut resources = DictionaryEncoder::new(objects);
        resources.object(b"Font", fonts);
        let resources = resources.finish();

        let form = objects.add(&FormDictionary { fields, resources })?;
        Ok(ObjectRef::from_id(form.id()))
    }

    /// Writes the fields and groups in `tree`, which are in the group `group`, and returns
    /// references to them.
    fn write_fields(
        &self,
        tree: &FieldTree,
        group: Option<ObjectId>,
        objects: &mut ObjectStore,
    ) -> WriteResult<Vec<ObjectVariant>> {
        tree.nodes
            .iter()
            .map(|node| self.write_node(node, group, objects))
            .collect()
    }

    /// Writes the field or group `node`, which is in the group `group`, and returns a
    /// reference to it.
    ///
    /// # Errors
    /// Fails as [`Self::write`] does.
    pub(crate) fn write_node(
        &self,
        node: &FieldNode,
        group: Option<ObjectId>,
        objects: &mut ObjectStore,
    ) -> WriteResult<ObjectVariant> {
        let object = match &node.content {
            FieldNodeContent::Field(id) => {
                let object = self.field(*id)?;
                let reference = ObjectRef::from_id(object.reference.id());
                let field = PlacedField {
                    object,
                    name: &node.name,
                    group,
                };
                objects.fill(reference, &field)?;
                reference.id()
            }
            FieldNodeContent::Group(tree) => {
                let reference = objects.reserve()?;
                let kids = self.write_fields(tree, Some(reference.id()), objects)?;
                let field_group = FieldGroup {
                    name: &node.name,
                    group,
                    kids,
                };
                objects.fill(reference, &field_group)?;
                reference.id()
            }
        };
        Ok(ObjectVariant::Reference(object))
    }
}

/// A group of fields.
struct FieldGroup<'a> {
    /// The part of the group's full name that the groups above do not state.
    name: &'a str,
    /// The group this one is in.
    group: Option<ObjectId>,
    /// The fields and groups in it.
    kids: Vec<ObjectVariant>,
}

impl ToPdfObject for FieldGroup<'_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.entry(b"T", &TextString(self.name))?;
        if let Some(group) = self.group {
            dictionary.object(b"Parent", ObjectVariant::Reference(group));
        }
        dictionary.object(b"Kids", ObjectVariant::Array(self.kids.clone().into()));
        Ok(dictionary.finish())
    }
}

/// The form with its fields written.
struct FormDictionary {
    /// The fields and groups that are in no group.
    fields: Vec<ObjectVariant>,
    /// The fonts of default appearances.
    resources: ObjectVariant,
}

impl ToPdfObject for FormDictionary {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.object(b"Fields", ObjectVariant::Array(self.fields.clone().into()));
        dictionary.object(b"DR", self.resources.clone());
        Ok(dictionary.finish())
    }
}
