//! Optional-content layers.

use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    encode::ToPdfObject,
    error::WriteResult,
    object_store::ObjectStore,
    resource_builder::{Resource, ResourceCategory},
};

/// A layer the reader can show or hide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layer {
    /// The name shown to the reader.
    pub name: String,
    /// Whether the layer is shown when the document opens.
    pub visible: bool,
    /// Whether the layer is printed.
    pub printed: bool,
}

impl Resource for Layer {
    const CATEGORY: ResourceCategory = ResourceCategory::Properties;
}

impl ToPdfObject for Layer {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write an optional content group")
    }
}
