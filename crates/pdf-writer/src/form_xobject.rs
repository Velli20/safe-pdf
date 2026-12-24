//! Reusable content.

use pdf_graphics::rect::Rect;
use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    content_builder::ContentBuilder,
    encode::ToPdfObject,
    error::WriteResult,
    object_store::ObjectStore,
    resource_builder::{Resource, ResourceBuilder, ResourceCategory},
};

/// Whether a form is composited as a unit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FormGroup {
    /// The form's objects are painted one by one, as if drawn in place.
    #[default]
    None,
    /// The form is composited first and then painted as one object.
    Transparency {
        /// Whether it is composited without seeing the backdrop.
        isolated: bool,
        /// Whether each object replaces earlier ones rather than blending with them.
        knockout: bool,
    },
}

/// Content drawn once and used any number of times, also as an annotation appearance.
#[derive(Debug)]
pub struct FormXObject {
    /// The bounds the content is clipped to.
    pub(crate) bounds: Rect,
    /// How the form is composited.
    pub(crate) group: FormGroup,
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
