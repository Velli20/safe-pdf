//! Opacity, blending and soft masks.

use pdf_graphics::{AlphaConstant, BlendMode, MaskMode};
use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    encode::ToPdfObject,
    error::WriteResult,
    form_xobject::FormXObject,
    object_ref::ObjectRef,
    object_store::ObjectStore,
    resource_builder::{Resource, ResourceCategory},
};

/// Transparency parameters, written as an `ExtGState` dictionary.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphicsState {
    /// The opacity of fills and images.
    pub fill_alpha: AlphaConstant,
    /// The opacity of strokes.
    pub stroke_alpha: AlphaConstant,
    /// How colors combine with the backdrop.
    pub blend_mode: BlendMode,
    /// A mask that varies the opacity, if any.
    pub soft_mask: Option<SoftMask>,
}

/// A form whose rendering masks what is drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct SoftMask {
    /// The form, which must be a transparency group.
    pub form: ObjectRef<FormXObject>,
    /// Whether the form's alpha or luminosity is the mask.
    pub mode: MaskMode,
}

impl Default for GraphicsState {
    /// The state a page starts with: opaque, normally blended and unmasked.
    fn default() -> Self {
        Self {
            fill_alpha: AlphaConstant::OPAQUE,
            stroke_alpha: AlphaConstant::OPAQUE,
            blend_mode: BlendMode::Normal,
            soft_mask: None,
        }
    }
}

impl Resource for GraphicsState {
    const CATEGORY: ResourceCategory = ResourceCategory::GraphicsState;
}

impl ToPdfObject for GraphicsState {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        todo!("write /ca, /CA, /BM and /SMask, resetting the mask with /None")
    }
}
