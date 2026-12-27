//! Named printing inks.

use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    device_color::DeviceColor,
    linear_function::LinearFunction,
    object_store::ObjectStore,
    object_write_error::ObjectWriteResult,
    resource_builder::{Resource, ResourceCategory},
    to_pdf_object::ToPdfObject,
};

/// A named printing ink with the color shown where the ink is unavailable.
#[derive(Debug, Clone, PartialEq)]
pub struct SpotColor {
    /// The ink's name, such as a Pantone reference.
    pub name: String,
    /// The CMYK equivalent of the full tint.
    pub fallback: [f32; 4],
}

impl Resource for SpotColor {
    const CATEGORY: ResourceCategory = ResourceCategory::ColorSpace;
}

impl ToPdfObject for SpotColor {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let tint_transform = LinearFunction {
            start: &[0.0; 4],
            end: &self.fallback,
        };
        Ok(ObjectVariant::Array(
            vec![
                ObjectVariant::name_from_bytes(b"Separation"),
                ObjectVariant::name_from_bytes(self.name.as_bytes()),
                ObjectVariant::name_from_bytes(DeviceColor::Cmyk.name()),
                tint_transform.to_pdf_object(objects)?,
            ]
            .into(),
        ))
    }
}
