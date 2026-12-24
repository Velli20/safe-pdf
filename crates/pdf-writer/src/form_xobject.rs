//! Reusable content.

use pdf_graphics::rect::Rect;
use pdf_object_reader::object_variant::ObjectVariant;
use pdf_resources::form::TransparencyGroup;

use crate::{
    content_builder::ContentBuilder,
    encode::ToPdfObject,
    error::WriteResult,
    object_store::ObjectStore,
    resource_builder::{Resource, ResourceBuilder, ResourceCategory},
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
    pub(crate) content: ContentBuilder,
    /// What the content uses.
    pub(crate) resources: ResourceBuilder,
}

impl Resource for FormXObject {
    const CATEGORY: ResourceCategory = ResourceCategory::XObject;
}

impl ToPdfObject for FormXObject {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write a form stream with /BBox, /Group and /Resources")
    }
}
