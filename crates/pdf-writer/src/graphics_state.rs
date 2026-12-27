//! Opacity, blending and soft masks.

use pdf_graphics::{AlphaConstant, BlendMode, MaskMode};
use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    dictionary_encoder::DictionaryEncoder,
    error::WriteError,
    form_xobject::FormXObject,
    object_ref::ObjectRef,
    object_store::ObjectStore,
    object_write_error::ObjectWriteResult,
    resource_builder::{Resource, ResourceCategory},
    to_pdf_object::ToPdfObject,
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
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"ExtGState");
        dictionary.entry(b"ca", &self.fill_alpha.value())?;
        dictionary.entry(b"CA", &self.stroke_alpha.value())?;
        dictionary.entry(b"BM", &self.blend_mode)?;
        match &self.soft_mask {
            Some(mask) => dictionary.entry(b"SMask", mask)?,
            // Stated so that the state also ends a mask set before it.
            None => dictionary.name(b"SMask", b"None"),
        }
        Ok(dictionary.finish())
    }
}

impl ToPdfObject for SoftMask {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mode: &[u8] = match self.mode {
            MaskMode::Alpha => b"Alpha",
            MaskMode::Luminosity => b"Luminosity",
            MaskMode::Unknown(_) => return Err(WriteError::UnsupportedMaskMode.into()),
        };
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"Mask");
        dictionary.name(b"S", mode);
        dictionary.entry(b"G", &self.form)?;
        Ok(dictionary.finish())
    }
}
