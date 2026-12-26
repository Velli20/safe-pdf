//! Signature fields.

use pdf_annotation_core::metadata::AnnotationFlags;
use pdf_graphics::rect::Rect;
use pdf_object_reader::{object_id::ObjectId, object_variant::ObjectVariant};

use crate::{
    annotation_object::AnnotationObject,
    dictionary_encoder::DictionaryEncoder,
    error::WriteResult,
    object_ref::ObjectRef,
    object_store::ObjectStore,
    page::Page,
    structure_role::StructureRole,
    structure_tree::{StructureElement, StructureTree},
    to_pdf_object::{TextString, ToPdfObject},
};

/// A signature field that is also its only widget, which shows nothing.
#[derive(Debug, Clone)]
pub(crate) struct SignatureField {
    /// The object the field and widget will be written as.
    pub(crate) widget: ObjectRef<AnnotationObject>,
    /// The full name, which is read out as well.
    pub(crate) name: String,
    /// The signature dictionary.
    pub(crate) signature: ObjectId,
    /// The page the widget is on.
    pub(crate) page: ObjectRef<Page>,
}

impl SignatureField {
    /// Makes the widget part of the logical structure `tree`.
    pub(crate) fn tag(&self, tree: &mut StructureTree) {
        let parent = tree.document_element();
        let element = tree.add(parent, StructureElement::new(StructureRole::Form));
        tree.attach_annotation(element, self.widget, self.page);
    }
}

/// A signature field in its place in the hierarchy of the form.
pub(crate) struct PlacedSignatureField<'a> {
    /// The field.
    pub(crate) field: &'a SignatureField,
    /// The part of its full name that the groups above do not state.
    pub(crate) name: &'a str,
    /// The group the field is in.
    pub(crate) group: Option<ObjectId>,
}

impl ToPdfObject for PlacedSignatureField<'_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let flags = AnnotationFlags::PRINT | AnnotationFlags::LOCKED;
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"Annot");
        dictionary.name(b"Subtype", b"Widget");
        dictionary.name(b"FT", b"Sig");
        dictionary.entry(b"T", &TextString(self.name))?;
        dictionary.entry(b"TU", &TextString(&self.field.name))?;
        if let Some(group) = self.group {
            dictionary.object(b"Parent", ObjectVariant::Reference(group));
        }
        dictionary.object(b"V", ObjectVariant::Reference(self.field.signature));
        dictionary.entry(b"P", &self.field.page)?;
        dictionary.entry(b"Rect", &Rect::new(0.0, 0.0))?;
        dictionary.entry(b"F", &i64::from(flags.bits()))?;
        Ok(dictionary.finish())
    }
}
