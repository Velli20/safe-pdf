//! Reusable content.

use pdf_graphics::rect::Rect;
use pdf_object_reader::object_variant::ObjectVariant;
use pdf_resources::form::TransparencyGroup;

use crate::{
    device_color::DeviceColor,
    dictionary_encoder::DictionaryEncoder,
    drawn_content::DrawnContent,
    object_store::ObjectStore,
    object_write_error::ObjectWriteResult,
    resource_builder::{Resource, ResourceCategory},
    to_pdf_object::ToPdfObject,
};

/// Content drawn once and used any number of times, also as an annotation appearance.
#[derive(Debug)]
pub struct FormXObject {
    /// The bounds the content is clipped to.
    pub(crate) bounds: Rect,
    /// The group the form is composited as, or `None` to paint its objects one by one, as
    /// if drawn in place.
    pub(crate) group: Option<TransparencyGroup>,
    /// What the form draws.
    pub(crate) content: DrawnContent,
}

impl Resource for FormXObject {
    const CATEGORY: ResourceCategory = ResourceCategory::XObject;
}

impl ToPdfObject for FormXObject {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"XObject");
        dictionary.name(b"Subtype", b"Form");
        dictionary.entry(b"BBox", &self.bounds)?;
        dictionary.optional(b"Group", self.group.as_ref())?;
        self.content.to_stream(dictionary)
    }
}

impl ToPdfObject for TransparencyGroup {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"Group");
        dictionary.name(b"S", b"Transparency");
        dictionary.entry(b"I", &self.isolated)?;
        dictionary.entry(b"K", &self.knockout)?;
        if self.isolated {
            // Luminosity masks need their group to state the space it is blended in. Other
            // groups inherit theirs.
            dictionary.name(b"CS", DeviceColor::Rgb.name());
        }
        Ok(dictionary.finish())
    }
}
